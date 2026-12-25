use cow_utils::CowUtils;

use crate::support::*;

/// Every reporter `--reporter` selects.
const REPORTERS: [&str; 11] = [
    "default",
    "json",
    "checkstyle",
    "github",
    "gitlab",
    "azure-devops",
    "unix",
    "agent",
    "sarif",
    "stylish",
    "junit",
];

#[test]
fn reporter_defaults_to_the_execution_environment() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Example.java", "class Example {long value=10l;}\n");

    let cases = [
        (&[][..], "default"),
        (&[("AI_AGENT", "audit")], "agent"),
        (&[("GITHUB_ACTIONS", "true")], "github"),
        (&[("AI_AGENT", "audit"), ("GITHUB_ACTIONS", "true")], "agent"),
        (&[("AI_AGENT", ""), ("GITHUB_ACTIONS", "false")], "default"),
    ];
    for (env, reporter) in cases {
        for command in ["check", "format", "lint"] {
            let actual = robusta_in_dir_with_env(&[command, "Example.java"], &temp.dir, env);
            let explicit =
                robusta_in_dir(&[command, "--reporter", reporter, "Example.java"], &temp.dir);
            assert_eq!(actual.status, explicit.status, "{command} {env:?}");
            assert_eq!(actual.stderr, explicit.stderr, "{command} {env:?}");
            assert_eq!(run_summary(&actual), run_summary(&explicit), "{command} {env:?}");
            assert_eq!(
                stdout_without_summary(&actual),
                stdout_without_summary(&explicit),
                "{command} {env:?}"
            );
        }

        let rules = robusta_in_dir_with_env(&["lint", "--rules"], &temp.dir, env);
        let explicit = robusta_in_dir(&["lint", "--rules", "--reporter", reporter], &temp.dir);
        assert_eq!(rules.stdout, explicit.stdout, "{env:?}");
    }
}

#[test]
fn explicit_reporter_overrides_the_execution_environment() {
    let temp = TempJava::new("class Example{int value;}\n");
    let env = [("AI_AGENT", "audit"), ("GITHUB_ACTIONS", "true")];
    let args = ["format", "--reporter", "json", "Example.java"];

    let actual = robusta_in_dir_with_env(&args, &temp.dir, &env);
    let explicit = robusta_in_dir(&args, &temp.dir);
    assert_eq!(json_report(&stdout(&actual)), json_report(&stdout(&explicit)));
    assert_eq!(actual.stderr, explicit.stderr);
    assert_eq!(actual.status, explicit.status);
}

#[test]
fn windows_paths_are_normalized_and_redacted_without_changing_source_escapes() {
    let path = std::path::Path::new(r"C:\temp\Example.java");
    assert_eq!(presentation_path(path), "C:/temp/Example.java");
    assert_eq!(
        redact_dir(r"C:/temp/Example.java: class Caf\u00e9 {}", std::path::Path::new(r"C:\temp")),
        r"<temp>/Example.java: class Caf\u00e9 {}"
    );
}

#[test]
fn warning_controls_set_output_and_exit_policy_for_lint_bearing_commands() {
    let warnings = TempProject::new();
    warnings.write("robusta.yaml", "lint:\n  rules:\n    modifier-order: warn\n");
    warnings.write("Example.java", "class Example {\n  static public int value;\n}\n");

    for command in ["lint", "check"] {
        let default = robusta_in_dir(&[command, "Example.java"], &warnings.dir);
        assert_eq!(default.status.code(), Some(0), "{command}: {}", stdout(&default));
        assert!(stdout(&default).contains("modifier-order:"), "{command}");
        assert!(default.stderr.is_empty(), "{command}: {}", stderr(&default));

        let denied = robusta_in_dir(&[command, "--deny-warnings", "Example.java"], &warnings.dir);
        assert_eq!(denied.status.code(), Some(1), "{command}: {}", stdout(&denied));

        let threshold =
            robusta_in_dir(&[command, "--max-warnings", "0", "Example.java"], &warnings.dir);
        assert_eq!(threshold.status.code(), Some(1), "{command}: {}", stdout(&threshold));
        assert!(threshold.stderr.is_empty(), "{command}: {}", stderr(&threshold));
        assert!(
            run_summary(&threshold).contains("Exceeded maximum number of warnings. Found 1.\n"),
            "{command}: {}",
            stdout(&threshold)
        );

        let within_budget =
            robusta_in_dir(&[command, "--max-warnings", "1", "Example.java"], &warnings.dir);
        assert_eq!(within_budget.status.code(), Some(0), "{command}");

        let quiet_denied =
            robusta_in_dir(&[command, "--quiet", "--deny-warnings", "Example.java"], &warnings.dir);
        assert_eq!(quiet_denied.status.code(), Some(1), "{command}");
        assert!(
            stdout_without_summary(&quiet_denied).is_empty(),
            "{command}: {}",
            stdout(&quiet_denied)
        );
        assert!(quiet_denied.stderr.is_empty(), "{command}: {}", stderr(&quiet_denied));

        let silent_threshold = robusta_in_dir(
            &[command, "--silent", "--max-warnings", "0", "Example.java"],
            &warnings.dir,
        );
        assert_eq!(silent_threshold.status.code(), Some(1), "{command}");
        assert_eq!(stdout_without_summary(&silent_threshold), "", "{command}");
        assert_eq!(run_summary(&silent_threshold), run_summary(&threshold), "{command}");
        assert!(silent_threshold.stderr.is_empty(), "{command}");
    }

    let mixed = TempProject::new();
    mixed.write(
        "robusta.yaml",
        "lint:\n  rules:\n    modifier-order: warn\n    uppercase-long-suffix: deny\n",
    );
    mixed.write("Example.java", "class Example {\n  static public long value = 10l;\n}\n");

    for command in ["lint", "check"] {
        let quiet = robusta_in_dir(&[command, "--quiet", "Example.java"], &mixed.dir);
        assert_eq!(quiet.status.code(), Some(1), "{command}: {}", stdout(&quiet));
        assert!(!stdout(&quiet).contains("modifier-order:"), "{command}");
        assert!(stdout(&quiet).contains("uppercase-long-suffix:"), "{command}");
        assert!(quiet.stderr.is_empty(), "{command}: {}", stderr(&quiet));

        let silent = robusta_in_dir(&[command, "--silent", "Example.java"], &mixed.dir);
        assert_eq!(silent.status.code(), Some(1), "{command}");
        assert_eq!(stdout_without_summary(&silent), "", "{command}");
        assert!(silent.stderr.is_empty(), "{command}");
    }
}

#[test]
fn configured_warning_limits_combine_with_the_flags() {
    let temp = TempProject::new();
    temp.write("Example.java", "class Example {\n  static public int value;\n}\n");
    let rules = "  rules:\n    modifier-order: warn\n";

    for (option, flags, code, exceeded) in [
        ("deny-warnings: true", &[][..], 1, false),
        ("deny-warnings: false", &[][..], 0, false),
        ("deny-warnings: false", &["--deny-warnings"][..], 1, false),
        ("deny-warnings: true", &["--max-warnings", "1"][..], 1, false),
        ("max-warnings: 0", &[][..], 1, true),
        ("max-warnings: 1", &[][..], 0, false),
        ("max-warnings: 0", &["--max-warnings", "1"][..], 0, false),
        ("max-warnings: 1", &["--max-warnings", "0"][..], 1, true),
        ("max-warnings: 1", &["--deny-warnings"][..], 1, false),
    ] {
        temp.write("robusta.yaml", &format!("lint:\n  options:\n    {option}\n{rules}"));
        for command in ["lint", "check"] {
            let mut args = vec![command];
            args.extend_from_slice(flags);
            args.push("Example.java");
            let output = robusta_in_dir(&args, &temp.dir);
            assert_eq!(output.status.code(), Some(code), "{option} {args:?}: {}", stderr(&output));
            assert_eq!(
                run_summary(&output).contains("Exceeded maximum number of warnings. Found 1.\n"),
                exceeded,
                "{option} {args:?}"
            );
            assert!(output.stderr.is_empty(), "{option} {args:?}: {}", stderr(&output));
        }
        if flags.is_empty() {
            let stdin = robusta_with_stdin(
                &["lint", "--stdin-filepath", "Virtual.java"],
                &temp.dir,
                "class Virtual {\n  static public int value;\n}\n",
            );
            assert_eq!(stdin.status.code(), Some(code), "{option}: {}", stderr(&stdin));
        }
    }

    // `format` reports no warnings, so the limits leave a formatted file passing.
    temp.write("robusta.yaml", "lint:\n  options:\n    deny-warnings: true\n    max-warnings: 0\n");
    temp.write("Example.java", "class Example {}\n");
    let format = robusta_in_dir(&["format", "Example.java"], &temp.dir);
    assert_eq!(format.status.code(), Some(0), "{}", stderr(&format));
}

#[test]
fn warning_limits_are_main_only_for_every_command() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  options:\n    max-warnings: 0\n  rules:\n    modifier-order: warn\n",
    );
    temp.write("nested/Nested.java", "class Nested {\n  static public int value;\n}\n");

    for (option, name) in [
        ("deny-warnings: true", "lint.options.deny-warnings"),
        ("max-warnings: 0", "lint.options.max-warnings"),
    ] {
        temp.write(
            "nested/robusta.yaml",
            &format!("lint:\n  options:\n    {option}\n  rules:\n    modifier-order: warn\n"),
        );
        for command in ["lint", "check", "format"] {
            let output = robusta_in_dir(&[command, "."], &temp.dir);
            assert_eq!(output.status.code(), Some(2), "{command} {option}: {}", stderr(&output));
            assert!(output.stdout.is_empty(), "{command} {option}");
            let message = stderr(&output);
            assert!(
                message.contains("nested")
                    && message.contains(&format!(
                        "robusta.yaml: {name} is only supported in the main configuration; move the option to the main configuration"
                    )),
                "{command} {option}: {message}"
            );
        }
        // Only the main configuration is read, so its limit applies to the nested file.
        let single = robusta_in_dir(&["lint", "--no-nested-config", "."], &temp.dir);
        assert_eq!(single.status.code(), Some(1), "{option}: {}", stderr(&single));
        assert!(stdout(&single).contains("Exceeded maximum number of warnings. Found 1."));
        // An explicit `--config` is the main configuration, so its option applies.
        let explicit = robusta_in_dir(&["lint", "--config", "nested/robusta.yaml", "."], &temp.dir);
        assert_eq!(explicit.status.code(), Some(1), "{option}: {}", stderr(&explicit));
        // Run from inside, the nested configuration is the main one.
        let inside = robusta_in_dir(&["lint", "."], &temp.dir.join("nested"));
        assert_eq!(inside.status.code(), Some(1), "{option}: {}", stderr(&inside));
    }
}

#[test]
fn silent_hides_parse_diagnostics_without_hiding_failure() {
    let temp = TempProject::new();
    temp.write("Broken.java", "class Broken { int ; }\n");

    for command in ["lint", "check"] {
        let output = robusta_in_dir(&[command, "--silent", "Broken.java"], &temp.dir);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(stdout_without_summary(&output), "", "{command}");
        assert!(run_summary(&output).contains("Found 0 warnings and 1 error."), "{command}");
        assert!(output.stderr.is_empty(), "{command}");
    }
}

#[test]
fn machine_reporters_filter_output_without_changing_warning_counts() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    modifier-order: warn\n    uppercase-long-suffix: deny\n",
    );
    temp.write("Example.java", "class Example {\n  static public long value = 10l;\n}\n");

    for command in ["lint", "check"] {
        let quiet =
            robusta_in_dir(&[command, "--quiet", "--reporter", "json", "Example.java"], &temp.dir);
        assert_eq!(quiet.status.code(), Some(1), "{command}: {}", stderr(&quiet));
        assert!(quiet.stderr.is_empty(), "{command}");
        assert!(!stdout(&quiet).contains("modifier-order"), "{command}");
        assert!(stdout(&quiet).contains("uppercase-long-suffix"), "{command}");
        assert_eq!(json_findings(&stdout(&quiet)).len(), 1, "{command}");

        let counted = robusta_in_dir(
            &[command, "--quiet", "--max-warnings", "0", "--reporter", "json", "Example.java"],
            &temp.dir,
        );
        assert_eq!(counted.status.code(), Some(1), "{command}");
        assert!(!stdout(&counted).contains("modifier-order"), "{command}");

        // `--silent` leaves the document, with no diagnostic in it.
        let silent =
            robusta_in_dir(&[command, "--silent", "--reporter", "json", "Example.java"], &temp.dir);
        assert_eq!(silent.status.code(), Some(1), "{command}");
        assert!(stdout(&silent).contains("\"diagnostics\": []"), "{command}: {}", stdout(&silent));
        assert!(silent.stderr.is_empty(), "{command}");
    }
}

#[test]
fn default_reporter_is_explicit_and_human_alias_is_rejected() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Example.java", "class Example { long value = 10l; }\n");

    let output = robusta_in_dir(&["lint", "--reporter", "default", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(output.stderr.is_empty(), "{}", stderr(&output));
    insta::assert_snapshot!(stdout_without_summary(&output), @"

     x uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ,-[Example.java:1:32]
    1 | class Example { long value = 10l; }
      :                                ^
      `----
     help: Replace the lowercase suffix with `L`.
    ");

    let alias = robusta_in_dir(&["lint", "--reporter", "human", "Example.java"], &temp.dir);
    assert_eq!(alias.status.code(), Some(2));
    assert_eq!(alias.stdout.len(), 0);
    assert!(stderr(&alias).cow_replace('\n', " ").contains(
        "unknown reporter `human` (expected default, json, checkstyle, github, gitlab, azure-devops, unix, agent, sarif, stylish, or junit)"
    ));
}

#[test]
fn default_reporter_displays_source_controls_without_terminal_effects() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    unused-import: deny\n");
    temp.write(
        "Example.java",
        "// \u{1b}[2J\u{1b}]0;title\u{7}\u{8}\0\u{7f}\u{85}\nimport java.util.Li\u{1b}cst;\nclass Example {}\n",
    );

    for color in ["never", "always"] {
        let output = robusta_in_dir(&["lint", "--color", color, "Example.java"], &temp.dir);
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stderr.is_empty(), "{}", stderr(&output));
        let report = stdout_without_summary(&output);
        assert!(
            report.contains("<U+001B>[2J<U+001B>]0;title<U+0007><U+0008><U+0000><U+007F><U+0085>"),
            "{report:?}"
        );
        assert!(report.contains("imported name `Licst`"), "{report:?}");
        assert!(report.contains("import java.util.Li<U+001B>cst;"), "{report:?}");
        assert!(!report.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\u{1b}')));
        assert!(!report.contains("\u{1b}[2J") && !report.contains("\u{1b}]"));
        if color == "never" {
            assert!(!report.contains('\u{1b}'));
            assert!(report.contains("^^^^^^^^^^^^^"), "{report:?}");
        } else {
            assert!(report.contains("\u{1b}["));
        }
    }
}

#[test]
fn default_reporter_shows_a_wide_line_whole() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    let text = "x".repeat(1200);
    temp.write(
        "Wide.java",
        &format!(
            "class Wide {{\n    long a = 10l; String text = \"{text}\";\n    long b = 20l;\n}}\n"
        ),
    );

    let output = robusta_in_dir(
        &["lint", "--reporter", "default", "--color", "never", "Wide.java"],
        &temp.dir,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    insta::assert_snapshot!(stdout_without_summary(&output).cow_replace(&text, "<1200 x>"), @r#"

     x uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ,-[Wide.java:2:16]
    1 | class Wide {
    2 |     long a = 10l; String text = "<1200 x>";
      :                ^
    3 |     long b = 20l;
      `----
     help: Replace the lowercase suffix with `L`.

     x uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ,-[Wide.java:3:16]
    2 |     long a = 10l; String text = "<1200 x>";
    3 |     long b = 20l;
      :                ^
    4 | }
      `----
     help: Replace the lowercase suffix with `L`.
    "#);
}

#[test]
fn default_reporter_writes_invisible_characters_as_code_points() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write(
        "Totals.java",
        "class Totals {\n    long count = 1L;\n    long count\u{200b} = 2L;\n    String bell = \"\u{7}\";\n}\n",
    );
    temp.write("Tabs.java", "class Tabs {\n\tlong n = 10l;\n}\n");

    let output = robusta_in_dir(
        &["lint", "--reporter", "default", "--color", "never", "Totals.java", "Tabs.java"],
        &temp.dir,
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    insta::assert_snapshot!(stdout_without_summary(&output), @r#"

     x uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ,-[Tabs.java:2:13]
    1 | class Tabs {
    2 |     long n = 10l;
      :                ^
    3 | }
      `----
     help: Replace the lowercase suffix with `L`.

     x Identifier `count` has already been declared
      ,-[Totals.java:2:10]
    1 | class Totals {
    2 |     long count = 1L;
      :          ^^|^^
      :            `-- `count` has already been declared here
    3 |     long count<U+200B> = 2L;
      :          ^^^^^^|^^^^^^
      :                `-- It can not be redeclared here
    4 |     String bell = "<U+0007>";
      `----
    "#);
}

#[test]
fn default_reporter_color_control_preserves_plain_output() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    modifier-order: warn\n    uppercase-long-suffix: deny\n",
    );
    temp.write("Example.java", "class Example { static public long value = 10l; }\n");

    let always = robusta_in_dir(
        &["lint", "--color", "always", "--reporter", "default", "Example.java"],
        &temp.dir,
    );
    let colored = stdout(&always);
    assert_eq!(always.status.code(), Some(1), "{colored}");
    assert!(always.stderr.is_empty(), "{}", stderr(&always));
    assert!(colored.contains("\x1b["), "{colored:?}");
    assert!(colored.contains("modifier-order:"), "{colored:?}");
    assert!(colored.contains("uppercase-long-suffix:"), "{colored:?}");
    assert!(colored.contains("Example.java"), "{colored:?}");

    let never = robusta_in_dir(
        &["lint", "--color", "never", "--reporter", "default", "Example.java"],
        &temp.dir,
    );
    assert_eq!(never.status.code(), Some(1), "{}", stdout(&never));
    assert!(!stdout(&never).contains("\x1b["));
    insta::assert_snapshot!(stdout_without_summary(&never), @"

     ! modifier-order: modifiers are not in the canonical order
      ,-[Example.java:1:17]
    1 | class Example { static public long value = 10l; }
      :                 ^^^^^^|^^^^^^||
      :                       |      |`-- `public` should appear earlier
      :                       |      `-- `static` currently appears first
      :                       `-- reorder this modifier run
      `----
     help: Reorder the modifiers into Java's customary sequence.

     x uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ,-[Example.java:1:46]
    1 | class Example { static public long value = 10l; }
      :                                              ^
      `----
     help: Replace the lowercase suffix with `L`.
    ");

    let no_color = robusta_in_dir_with_env(
        &["lint", "--color", "auto", "--reporter", "default", "Example.java"],
        &temp.dir,
        &[("NO_COLOR", "1")],
    );
    assert_eq!(no_color.status.code(), Some(1), "{}", stdout(&no_color));
    assert_eq!(stdout_without_summary(&no_color), stdout_without_summary(&never));
}

#[test]
fn default_reporter_draws_each_diagnostic_off_a_terminal() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    unused-import: warn\n");
    temp.write(
        "Dup.java",
        "class Dup {\n\n    int value() {\n        int x = 1;\n        int x = 2;\n        return x;\n    }\n}\n",
    );
    temp.write("Ok.java", "import java.util.List;\nclass Ok {}\n");

    let output =
        robusta_in_dir(&["lint", "--reporter", "default", "Dup.java", "Ok.java"], &temp.dir);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    insta::assert_snapshot!(stdout_without_summary(&output), @"

     x Identifier `x` has already been declared
      ,-[Dup.java:4:13]
    3 |     int value() {
    4 |         int x = 1;
      :             |
      :             `-- `x` has already been declared here
    5 |         int x = 2;
      :             |
      :             `-- It can not be redeclared here
    6 |         return x;
      `----

     ! unused-import: imported name `List` is never used
      ,-[Ok.java:1:18]
    1 | import java.util.List;
      :                  ^^^^
    2 | class Ok {}
      `----
     help: Remove the unused import.
    ");
}

#[test]
fn default_reporter_wraps_a_title_only_past_its_width() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    unused-import: warn\n");
    for (repeats, one_line) in [(28, true), (56, false)] {
        let name = "LongName".repeat(repeats);
        temp.write("Example.java", &format!("import a.{name};\nclass Example {{}}\n"));

        let output = robusta_in_dir(&["lint", "--reporter", "default", "Example.java"], &temp.dir);
        let stdout = stdout_without_summary(&output);
        let title = stdout.lines().find(|line| line.contains("unused-import")).unwrap();
        assert_eq!(title.ends_with("is never used"), one_line, "{stdout}");
    }
}

#[test]
fn ci_and_force_color_draw_the_default_report_in_color_unless_no_color_is_set() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Example.java", "class Example { long value = 10l; }\n");
    let lint = |color: &str, env: &[(&str, &str)]| {
        let args = ["lint", "--color", color, "--reporter", "default", "Example.java"];
        let output = robusta_in_dir_with_env(&args, &temp.dir, env);
        assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
        assert!(output.stderr.is_empty(), "{}", stderr(&output));
        stdout_without_summary(&output)
    };

    for env in [("CI", "true"), ("FORCE_COLOR", "1")] {
        let colored = lint("auto", &[env]);
        assert!(colored.contains("\x1b[") && colored.contains('×'), "{env:?}: {colored:?}");
        assert!(!colored.contains("\x1b]"), "{env:?}: {colored:?}");

        // Only the `default` report colors for them off a terminal.
        let stylish = robusta_in_dir_with_env(
            &["lint", "--reporter", "stylish", "Example.java"],
            &temp.dir,
            &[env],
        );
        assert!(!stdout(&stylish).contains("\x1b["), "{env:?}: {}", stdout(&stylish));
        let diff =
            robusta_in_dir_with_env(&["format", "--diff", "Example.java"], &temp.dir, &[env]);
        assert!(stdout(&diff).starts_with("--- Example.java\n"), "{env:?}: {}", stdout(&diff));
    }

    let never = lint("never", &[("CI", "true")]);
    assert_eq!(lint("never", &[("FORCE_COLOR", "1")]), never);
    insta::assert_snapshot!(never, @"

     × uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ╭─[Example.java:1:32]
    1 │ class Example { long value = 10l; }
      ·                                ─
      ╰────
     help: Replace the lowercase suffix with `L`.
    ");
    assert_eq!(lint("auto", &[("FORCE_COLOR", "0")]), lint("auto", &[]));

    // `NO_COLOR` that is not empty leaves the color out even where it is forced.
    for env in [("CI", "true"), ("FORCE_COLOR", "1")] {
        assert_eq!(lint("auto", &[env, ("NO_COLOR", "1")]), never, "{env:?}");
        assert_eq!(lint("auto", &[env, ("NO_COLOR", "")]), lint("auto", &[env]), "{env:?}");
    }
}

#[test]
fn machine_reporters_are_never_colored_and_the_human_document_obeys_the_policy() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Example.java", "class Example { long value = 10l; }\n");

    for reporter in [
        "json",
        "checkstyle",
        "github",
        "gitlab",
        "azure-devops",
        "unix",
        "agent",
        "sarif",
        "junit",
    ] {
        let output = robusta_in_dir(
            &["lint", "--color", "always", "--reporter", reporter, "Example.java"],
            &temp.dir,
        );

        assert_eq!(output.status.code(), Some(1), "{reporter}: {}", stderr(&output));
        assert!(output.stderr.is_empty(), "{reporter}");
        assert!(!stdout(&output).contains("\x1b["), "{reporter}: {}", stdout(&output));
    }

    // `stylish` is written for a person, so it colors on request and stays
    // plain otherwise.
    let colored = robusta_in_dir(
        &["lint", "--color", "always", "--reporter", "stylish", "Example.java"],
        &temp.dir,
    );
    assert_eq!(colored.status.code(), Some(1), "{}", stderr(&colored));
    assert_eq!(colored.stderr.len(), 0);
    assert!(stdout(&colored).contains("\x1b["), "{}", stdout(&colored));

    let plain = robusta_in_dir(
        &["lint", "--color", "never", "--reporter", "stylish", "Example.java"],
        &temp.dir,
    );
    assert_eq!(plain.status.code(), Some(1), "{}", stderr(&plain));
    assert!(!stdout(&plain).contains("\x1b["), "{}", stdout(&plain));
}

#[test]
fn stylish_reporter_covers_check_format_lint_filtering_and_clean_runs() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example { static public long value = 10l; }\n");

    let check = robusta_in_dir(&["check", "--reporter", "stylish", "Example.java"], &temp.dir);
    assert_eq!(check.status.code(), Some(1), "{}", stderr(&check));
    assert_eq!(check.stderr.len(), 0);
    insta::assert_snapshot!(stdout(&check), @r###"

    Example.java
      1:1   error  file is not formatted; run `robusta format --fix`  format
      1:17  warning  modifiers are not in the canonical order  modifier-order
      1:46  error  use uppercase `L` for the long literal suffix  uppercase-long-suffix

    ✖ 3 problems (2 errors, 1 warning)
    "###);

    let format = robusta_in_dir(&["format", "--reporter", "stylish", "Example.java"], &temp.dir);
    assert_eq!(format.status.code(), Some(1), "{}", stderr(&format));
    insta::assert_snapshot!(stdout(&format), @r###"

    Example.java
      1:1  error  file is not formatted; run `robusta format --fix`  format

    ✖ 1 problem (1 error, 0 warnings)
    "###);

    // `--quiet` shrinks the block and the count it closes with together.
    let quiet =
        robusta_in_dir(&["lint", "--quiet", "--reporter", "stylish", "Example.java"], &temp.dir);
    assert_eq!(quiet.status.code(), Some(1), "{}", stderr(&quiet));
    insta::assert_snapshot!(stdout(&quiet), @r###"

    Example.java
      1:46  error  use uppercase `L` for the long literal suffix  uppercase-long-suffix

    ✖ 1 problem (1 error, 0 warnings)
    "###);

    let silent =
        robusta_in_dir(&["lint", "--silent", "--reporter", "stylish", "Example.java"], &temp.dir);
    assert_eq!(silent.status.code(), Some(1), "{}", stderr(&silent));
    assert_eq!(silent.stdout.len(), 0);
    assert_eq!(silent.stderr.len(), 0);

    temp.write("Example.java", "class Example {}\n");
    let clean = robusta_in_dir(&["check", "--reporter", "stylish", "Example.java"], &temp.dir);
    assert_eq!(clean.status.code(), Some(0), "{}", stderr(&clean));
    assert_eq!(clean.stdout.len(), 0);
    assert_eq!(clean.stderr.len(), 0);
}

#[test]
fn junit_reporter_reports_files_as_suites_across_check_format_and_lint() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("First.java", "class First { static public long value = 10l; }\n");
    temp.write("Second.java", "class Second {\n  long other = 20L;\n}\n");

    let lint = robusta_in_dir(&["lint", "--reporter", "junit", "."], &temp.dir);
    assert_eq!(lint.status.code(), Some(1), "{}", stderr(&lint));
    assert_eq!(lint.stderr.len(), 0);
    insta::assert_snapshot!(stdout(&lint), @r###"
    <?xml version="1.0" encoding="UTF-8"?>
    <testsuites name="Robusta" tests="2" failures="1" errors="1">
        <testsuite name="First.java" tests="2" disabled="0" errors="1" failures="1">
            <testcase name="modifier-order">
                <failure message="modifiers are not in the canonical order">line 1, column 15, modifiers are not in the canonical order</failure>
            </testcase>
            <testcase name="uppercase-long-suffix">
                <error message="use uppercase `L` for the long literal suffix">line 1, column 44, use uppercase `L` for the long literal suffix</error>
            </testcase>
        </testsuite>
    </testsuites>
    "###);

    // A formatting-only scope reports the `format` diagnostic, and a
    // file with nothing to report is not a suite.
    let format = robusta_in_dir(&["format", "--reporter", "junit", "."], &temp.dir);
    assert_eq!(format.status.code(), Some(1), "{}", stderr(&format));
    insta::assert_snapshot!(stdout(&format), @r#"
    <?xml version="1.0" encoding="UTF-8"?>
    <testsuites name="Robusta" tests="1" failures="0" errors="1">
        <testsuite name="First.java" tests="1" disabled="0" errors="1" failures="0">
            <testcase name="format">
                <error message="file is not formatted; run `robusta format --fix`">line 1, column 1, file is not formatted; run `robusta format --fix`</error>
            </testcase>
        </testsuite>
    </testsuites>
    "#);

    let check = robusta_in_dir(&["check", "--reporter", "junit", "First.java"], &temp.dir);
    assert_eq!(check.status.code(), Some(1), "{}", stderr(&check));
    let report = stdout(&check);
    assert!(report.contains(r#"tests="3" failures="1" errors="2""#), "{report}");
    assert!(report.contains(r#"<testcase name="format">"#), "{report}");

    let silent = robusta_in_dir(&["lint", "--silent", "--reporter", "junit", "."], &temp.dir);
    assert_eq!(silent.status.code(), Some(1), "{}", stderr(&silent));
    assert!(stdout(&silent).contains(r#"tests="0""#), "{}", stdout(&silent));
    assert_eq!(silent.stderr.len(), 0);

    temp.write("First.java", "class First {\n  long value = 10L;\n}\n");
    let clean = robusta_in_dir(&["check", "--reporter", "junit", "."], &temp.dir);
    assert_eq!(clean.status.code(), Some(0), "{}", stderr(&clean));
    insta::assert_snapshot!(stdout(&clean), @r###"
    <?xml version="1.0" encoding="UTF-8"?>
    <testsuites name="Robusta" tests="0" failures="0" errors="0">

    </testsuites>
    "###);
}

#[test]
fn check_json_reporter_combines_formatting_and_lint_findings() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example { static public long value = 10l; }\n");

    let output = robusta_in_dir(&["check", "--reporter", "json", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    insta::assert_snapshot!(json_report(&stdout(&output)), @r#"
    { "diagnostics": [{"message": "file is not formatted; run `robusta format --fix`","code": "format","severity": "error","filename": "Example.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]},
    {"message": "modifiers are not in the canonical order","code": "modifier-order","severity": "warning","url": "https://robusta.rs/docs/guide/usage/linter/rules/modifier-order","help": "Reorder the modifiers into Java's customary sequence.","filename": "Example.java","labels": [{"label": "reorder this modifier run","span": {"offset": 16,"length": 13,"line": 1,"column": 17}},{"label": "`static` currently appears first","span": {"offset": 16,"length": 6,"line": 1,"column": 17}},{"label": "`public` should appear earlier","span": {"offset": 23,"length": 6,"line": 1,"column": 24}}]},
    {"message": "use uppercase `L` for the long literal suffix","code": "uppercase-long-suffix","severity": "error","url": "https://robusta.rs/docs/guide/usage/linter/rules/uppercase-long-suffix","help": "Replace the lowercase suffix with `L`.","filename": "Example.java","labels": [{"span": {"offset": 45,"length": 1,"line": 1,"column": 46}}]}],
                  "number_of_files": 1,
                  "number_of_rules": 7,
                  "threads_count": <measured>,
                  "start_time": <measured>
                }
    "#);
}

#[test]
fn lint_checkstyle_reporter_emits_rule_ids_severities_and_positions() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example {\n    static public long value = 10l;\n}\n");

    let output = robusta_in_dir(&["lint", "--reporter", "checkstyle", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    insta::assert_snapshot!(stdout(&output), @r#"<?xml version="1.0" encoding="utf-8"?><checkstyle version="4.3"><file name="Example.java"><error line="2" column="5" severity="warning" message="modifiers are not in the canonical order" source="modifier-order" /><error line="2" column="34" severity="error" message="use uppercase `L` for the long literal suffix" source="uppercase-long-suffix" /></file></checkstyle>"#);
}

#[test]
fn xml_reporters_stay_well_formed_when_a_path_holds_a_control_character() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    unused-import: deny\n");

    for reporter in ["checkstyle", "junit"] {
        let output = robusta_with_stdin(
            &["lint", "--reporter", reporter, "--stdin-filepath", "sr\u{1b}c/Example.java"],
            &temp.dir,
            "import java.util.List;\nclass Example {}\n",
        );
        let document = stdout(&output);

        assert_eq!(output.status.code(), Some(1), "{reporter}: {}", stderr(&output));
        assert!(document.contains(r#"name="sr\u001Bc/Example.java""#), "{reporter}: {document}");
        assert!(!document.chars().any(|c| c < ' ' && c != '\n'), "{reporter}: {document:?}");
    }
}

#[test]
fn lint_github_reporter_emits_workflow_annotations() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example {\n    static public long value = 10l;\n}\n");

    let output = robusta_in_dir(&["lint", "--reporter", "github", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    insta::assert_snapshot!(stdout_without_summary(&output), @r#"
    ::warning file=Example.java,line=2,endLine=2,col=5,endColumn=18,title=modifier-order::Example.java:2:5: modifiers are not in the canonical order
    ::error file=Example.java,line=2,endLine=2,col=34,endColumn=35,title=uppercase-long-suffix::Example.java:2:34: use uppercase `L` for the long literal suffix
    "#);
}

#[test]
fn lint_azure_devops_reporter_emits_native_annotations() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example {\n    static public long value = 10l;\n}\n");

    let output = robusta_in_dir(&["lint", "--reporter", "azure-devops", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    insta::assert_snapshot!(stdout_without_summary(&output), @r#"
    ##vso[task.logissue type=warning;sourcepath=Example.java;linenumber=2;columnnumber=5;code=modifier-order;]modifiers are not in the canonical order
    ##vso[task.logissue type=error;sourcepath=Example.java;linenumber=2;columnnumber=34;code=uppercase-long-suffix;]use uppercase `L` for the long literal suffix
    "#);
    assert!(!stdout(&output).contains("task.complete"));
}

#[test]
fn gitlab_and_unix_reporters_cover_check_format_and_lint() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example {\n static public long value=10l;\n}\n");

    for reporter in ["gitlab", "unix"] {
        for command in ["check", "format", "lint"] {
            let output =
                robusta_in_dir(&[command, "--reporter", reporter, "Example.java"], &temp.dir);
            let report = stdout(&output);

            assert_eq!(output.status.code(), Some(1), "{command}/{reporter}: {}", stderr(&output));
            assert!(output.stderr.is_empty(), "{command}/{reporter}: {}", stderr(&output));
            assert!(report.contains("Example.java"), "{command}/{reporter}: {report}");

            let checks_formatting = command != "lint";
            let checks_lints = command != "format";
            assert_eq!(
                report.contains(if reporter == "gitlab" {
                    "\"check_name\": \"format\""
                } else {
                    "[Error/format]"
                }),
                checks_formatting,
                "{command}/{reporter}: {report}"
            );
            assert_eq!(
                report.contains("uppercase-long-suffix"),
                checks_lints,
                "{command}/{reporter}: {report}"
            );
            assert_eq!(
                report.contains("modifier-order"),
                checks_lints,
                "{command}/{reporter}: {report}"
            );

            if reporter == "gitlab" {
                assert!(report.contains("\"fingerprint\":"), "{command}: {report}");
                if checks_lints {
                    assert!(report.contains("\"severity\": \"critical\""), "{command}: {report}");
                    assert!(report.contains("\"severity\": \"major\""), "{command}: {report}");
                }
            } else {
                let total = usize::from(checks_formatting) + 2 * usize::from(checks_lints);
                let suffix = if total == 1 { "problem" } else { "problems" };
                assert!(report.ends_with(&format!("\n{total} {suffix}\n")), "{command}: {report}");
                if checks_lints {
                    assert!(
                        report.contains("[Error/uppercase-long-suffix]"),
                        "{command}: {report}"
                    );
                    assert!(report.contains("[Warning/modifier-order]"), "{command}: {report}");
                }
            }
        }
    }
}

#[test]
fn agent_reporter_covers_check_format_lint_filtering_and_clean_runs() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example { static public long value = 10l; }\n");

    let check = robusta_in_dir(&["check", "--reporter", "agent", "Example.java"], &temp.dir);
    assert_eq!(check.status.code(), Some(1), "{}", stderr(&check));
    assert_eq!(check.stderr.len(), 0);
    insta::assert_snapshot!(stdout(&check), @"
    Example.java:1:1: error format: file is not formatted; run `robusta format --fix`
    Example.java:1:17: warning modifier-order: modifiers are not in the canonical order help: Reorder the modifiers into Java's customary sequence.
    Example.java:1:46: error uppercase-long-suffix: use uppercase `L` for the long literal suffix help: Replace the lowercase suffix with `L`.
    ");

    let format = robusta_in_dir(&["format", "--reporter", "agent", "Example.java"], &temp.dir);
    assert_eq!(format.status.code(), Some(1), "{}", stderr(&format));
    assert_eq!(format.stderr.len(), 0);
    insta::assert_snapshot!(stdout(&format), @"Example.java:1:1: error format: file is not formatted; run `robusta format --fix`");

    let lint = robusta_in_dir(&["lint", "--reporter", "agent", "Example.java"], &temp.dir);
    assert_eq!(lint.status.code(), Some(1), "{}", stderr(&lint));
    assert_eq!(lint.stderr.len(), 0);
    insta::assert_snapshot!(stdout(&lint), @"
    Example.java:1:17: warning modifier-order: modifiers are not in the canonical order help: Reorder the modifiers into Java's customary sequence.
    Example.java:1:46: error uppercase-long-suffix: use uppercase `L` for the long literal suffix help: Replace the lowercase suffix with `L`.
    ");

    let quiet =
        robusta_in_dir(&["lint", "--quiet", "--reporter", "agent", "Example.java"], &temp.dir);
    assert_eq!(quiet.status.code(), Some(1), "{}", stderr(&quiet));
    assert!(!stdout(&quiet).contains("modifier-order"));
    assert!(stdout(&quiet).contains("uppercase-long-suffix"));

    temp.write("Example.java", "class Example {}\n");
    let clean = robusta_in_dir(&["check", "--reporter", "agent", "Example.java"], &temp.dir);
    assert_eq!(clean.status.code(), Some(0), "{}", stderr(&clean));
    assert_eq!(clean.stdout.len(), 0);
    assert_eq!(clean.stderr.len(), 0);
}

#[test]
fn azure_devops_reporter_respects_warning_filters_and_policy_counts() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    modifier-order: warn\n");
    temp.write("Example.java", "class Example { static public int value; }\n");

    let quiet = robusta_in_dir(
        &["lint", "--quiet", "--reporter", "azure-devops", "Example.java"],
        &temp.dir,
    );
    assert_eq!(quiet.status.code(), Some(0), "{}", stderr(&quiet));
    assert_eq!(stdout_without_summary(&quiet), "");
    assert!(run_summary(&quiet).contains("Found 1 warning and 0 errors."), "{}", stdout(&quiet));
    assert_eq!(quiet.stderr.len(), 0);

    let counted = robusta_in_dir(
        &["lint", "--quiet", "--max-warnings", "0", "--reporter", "azure-devops", "Example.java"],
        &temp.dir,
    );
    assert_eq!(counted.status.code(), Some(1), "{}", stderr(&counted));
    assert_eq!(stdout_without_summary(&counted), "");
    assert!(run_summary(&counted).contains("Exceeded maximum number of warnings. Found 1.\n"));

    let silent = robusta_in_dir(
        &["lint", "--silent", "--reporter", "azure-devops", "Example.java"],
        &temp.dir,
    );
    assert_eq!(silent.status.code(), Some(0), "{}", stderr(&silent));
    assert_eq!(stdout_without_summary(&silent), "");
    assert_eq!(run_summary(&silent), run_summary(&quiet));
    assert_eq!(silent.stderr.len(), 0);
}

#[test]
fn check_github_reporter_exposes_formatting_as_an_annotation() {
    let temp = TempProject::new();
    temp.write("Example.java", "class Example { int value; }\n");

    let output = robusta_in_dir(&["check", "--reporter", "github", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    insta::assert_snapshot!(stdout_without_summary(&output), @"::error file=Example.java,line=1,endLine=1,col=1,endColumn=1,title=format::Example.java:1:1: file is not formatted; run `robusta format --fix`");
}

#[test]
fn check_azure_devops_reporter_exposes_formatting_as_an_annotation() {
    let temp = TempProject::new();
    temp.write("Example.java", "class Example { int value; }\n");

    let output =
        robusta_in_dir(&["check", "--reporter", "azure-devops", "Example.java"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    insta::assert_snapshot!(stdout_without_summary(&output), @"##vso[task.logissue type=error;sourcepath=Example.java;linenumber=1;columnnumber=1;code=format;]file is not formatted%3B run `robusta format --fix`");
    assert!(!stdout(&output).contains("task.complete"));
}

#[test]
fn invalid_reporter_spellings_are_rejected() {
    let temp = TempProject::new();

    for spelling in ["azure", "git-lab"] {
        let output = robusta_in_dir(&["lint", "--reporter", spelling, "."], &temp.dir);

        assert_eq!(output.status.code(), Some(2), "{spelling}");
        assert!(output.stdout.is_empty(), "{spelling}");
        assert!(
            stderr(&output).cow_replace('\n', " ").contains(&format!(
                "unknown reporter `{spelling}` (expected default, json, checkstyle, github, gitlab, azure-devops, unix, agent, sarif, stylish, or junit)"
            )),
            "{spelling}"
        );
    }
}

#[test]
fn check_sarif_reporter_exposes_formatting_as_a_rule_result() {
    let temp = TempProject::new();
    temp.write("Example.java", "class Example { int value; }\n");

    let output = robusta_in_dir(&["check", "--reporter", "sarif", "Example.java"], &temp.dir);
    let stdout = stdout(&output);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    assert!(stdout.contains(r#""version": "2.1.0""#));
    assert!(stdout.contains(r#""ruleId": "format""#));
    assert!(stdout.contains(r#""uri": "Example.java""#));
    assert!(stdout.contains(r#""startLine": 1"#));
    assert!(stdout.contains(r#""startColumn": 1"#));
}

#[test]
fn sarif_and_gitlab_reporters_carry_the_whole_finding_range() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    modifier-order: warn\n");
    temp.write("Multi.java", "class Multi {\n    static\n    public int value;\n}\n");
    temp.write("Single.java", "class Single { static public int value; }\n");

    let multi = robusta_in_dir(&["lint", "--reporter", "sarif", "Multi.java"], &temp.dir);
    let region = stdout(&multi);
    assert_eq!(multi.status.code(), Some(0), "{}", stderr(&multi));
    assert!(region.contains(r#""startLine": 2"#), "{region}");
    assert!(region.contains(r#""startColumn": 5"#), "{region}");
    assert!(region.contains(r#""endLine": 3"#), "{region}");
    assert!(region.contains(r#""endColumn": 11"#), "{region}");

    let single = robusta_in_dir(&["lint", "--reporter", "sarif", "Single.java"], &temp.dir);
    let region = stdout(&single);
    assert_eq!(single.status.code(), Some(0), "{}", stderr(&single));
    assert!(region.contains(r#""startLine": 1"#), "{region}");
    assert!(region.contains(r#""startColumn": 16"#), "{region}");
    assert!(region.contains(r#""endLine": 1"#), "{region}");
    assert!(region.contains(r#""endColumn": 29"#), "{region}");

    let multi = robusta_in_dir(&["lint", "--reporter", "gitlab", "Multi.java"], &temp.dir);
    let lines = stdout(&multi);
    assert_eq!(multi.status.code(), Some(0), "{}", stderr(&multi));
    assert!(lines.contains("\"begin\": 2"), "{lines}");
    assert!(lines.contains("\"end\": 3"), "{lines}");

    let single = robusta_in_dir(&["lint", "--reporter", "gitlab", "Single.java"], &temp.dir);
    let lines = stdout(&single);
    assert_eq!(single.status.code(), Some(0), "{}", stderr(&single));
    assert!(lines.contains("\"begin\": 1"), "{lines}");
    assert!(lines.contains("\"end\": 1"), "{lines}");
}

#[test]
fn the_gitlab_reporter_reports_paths_relative_to_the_repository_root() {
    let rooted = TempProject::new();
    std::fs::create_dir(rooted.dir.join(".git")).expect("failed to create .git dir");
    rooted.write("modules/core/Example.java", "class Example { int value; }\n");

    let nested = rooted.dir.join("modules").join("core");
    let below_root = robusta_in_dir(&["check", "--reporter", "gitlab", "Example.java"], &nested);
    let report = stdout(&below_root);
    assert_eq!(below_root.status.code(), Some(1), "{}", stderr(&below_root));
    assert!(report.contains(r#""path": "modules/core/Example.java""#), "{report}");

    // Outside a repository the selected path is reported unchanged, and the run
    // still succeeds.
    let unrooted = TempProject::new();
    unrooted.write("Example.java", "class Example { int value; }\n");

    let outside = robusta_in_dir(&["check", "--reporter", "gitlab", "Example.java"], &unrooted.dir);
    let report = stdout(&outside);
    assert_eq!(outside.status.code(), Some(1), "{}", stderr(&outside));
    assert!(report.contains(r#""path": "Example.java""#), "{report}");
}

/// A file name is not a URI, so the reporter has to encode one into the other.
/// The run reports three names that URI syntax would otherwise misread: a
/// space and a fragment marker, a name that only looks percent-encoded
/// already, and a non-ASCII name.
#[test]
fn the_sarif_reporter_encodes_artifact_paths_as_uri_references() {
    let temp = TempProject::new();
    let names = ["Example #1.java", "Example%20.java", "Caf\u{e9}.java"];
    for name in names {
        temp.write(name, "class Example { int value; }\n");
    }

    let mut args = vec!["check", "--reporter", "sarif"];
    args.extend(names);
    let output = robusta_in_dir(&args, &temp.dir);
    let stdout = stdout(&output);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);

    let document: serde_json::Value =
        serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}"));
    let mut uris: Vec<&str> = document["runs"][0]["results"]
        .as_array()
        .unwrap_or_else(|| panic!("no results: {stdout}"))
        .iter()
        .map(|result| {
            result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
                .as_str()
                .unwrap_or_else(|| panic!("no uri: {stdout}"))
        })
        .collect();
    uris.sort_unstable();

    // A raw `%` is encoded as data, so the name holding `%20` stays distinct
    // from the name holding a real space.
    assert_eq!(uris, ["Caf%C3%A9.java", "Example%20%231.java", "Example%2520.java"], "{stdout}");

    // Each reference still names the file the run actually read.
    let mut decoded: Vec<String> = uris
        .iter()
        .map(|uri| {
            percent_encoding::percent_decode_str(uri)
                .decode_utf8()
                .expect("an encoded UTF-8 path decodes as UTF-8")
                .into_owned()
        })
        .collect();
    decoded.sort();
    let mut expected: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
    expected.sort();
    assert_eq!(decoded, expected);
    for name in names {
        assert!(temp.dir.join(name).is_file(), "{name}");
    }
}

#[test]
fn a_jetbrains_terminal_gets_file_urls_only_in_the_reports_a_person_reads() {
    let temp = TempProject::new();
    temp.write("Caf\u{e9} one/Example.java", "class Example { int value; }\n");
    temp.write("Caf\u{e9} one/Broken.java", "class Broken {\n");
    let env = [("TERMINAL_EMULATOR", "JetBrains-JediTerm")];
    let run = |reporter, env: &[_]| {
        robusta_in_dir_with_env(&["check", "--reporter", reporter, "."], &temp.dir, env)
    };

    let dir = presentation_path(&working_dir_spelling(&temp.dir));
    let root = if cfg!(windows) { "file:///" } else { "file://" };
    let unmeasured = |output| json_report(&stdout_without_summary(&output));
    for reporter in REPORTERS {
        let report = unmeasured(run(reporter, &env));
        if matches!(reporter, "default" | "stylish") {
            for name in ["Example", "Broken"] {
                let url = format!("{root}{dir}/Caf%C3%A9%20one/{name}.java");
                assert!(report.contains(&url), "{reporter}: no {url} in {report}");
            }
        } else {
            assert_eq!(report, unmeasured(run(reporter, &[])), "{reporter}");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_file_url_names_a_symlink_rather_than_its_target() {
    let temp = TempProject::new();
    let target = temp.write("Target.java", "class Target { int value; }\n");
    std::os::unix::fs::symlink(&target, temp.dir.join("Alias.java"))
        .expect("failed to create file symlink");

    let env = [("TERMINAL_EMULATOR", "JetBrains-JediTerm")];
    let args = ["format", "--reporter", "stylish", "Alias.java"];
    let report = stdout(&robusta_in_dir_with_env(&args, &temp.dir, &env));

    let dir = presentation_path(&working_dir_spelling(&temp.dir));
    assert!(report.contains(&format!("file://{dir}/Alias.java\n")), "{report}");
}

#[test]
fn lint_sarif_reporter_describes_declared_rules() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    modifier-order: warn\n");
    temp.write("Example.java", "class Example { static public int value; }\n");

    let output = robusta_in_dir(&["lint", "--reporter", "sarif", "Example.java"], &temp.dir);
    let stdout = stdout(&output);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    assert!(stdout.contains(r#""id": "modifier-order""#));
    assert!(stdout.contains(
        r#""text": "Reports keyword modifiers that are not in Java's customary order.""#
    ));
}

#[test]
fn machine_reporters_emit_clean_documents() {
    let temp = TempProject::new();
    temp.write("Example.java", "class Example {}\n");

    let clean = robusta_in_dir(&["check", "--reporter", "json", "Example.java"], &temp.dir);
    assert_eq!(clean.status.code(), Some(0), "{}", stderr(&clean));
    assert_eq!(clean.stderr.len(), 0);
    insta::assert_snapshot!(json_report(&stdout(&clean)), @r#"
    { "diagnostics": [],
                  "number_of_files": 1,
                  "number_of_rules": 5,
                  "threads_count": <measured>,
                  "start_time": <measured>
                }
    "#);

    let clean_azure =
        robusta_in_dir(&["check", "--reporter", "azure-devops", "Example.java"], &temp.dir);
    assert_eq!(clean_azure.status.code(), Some(0), "{}", stderr(&clean_azure));
    assert_eq!(stdout_without_summary(&clean_azure), "");
    assert_eq!(clean_azure.stderr.len(), 0);

    let clean_gitlab =
        robusta_in_dir(&["check", "--reporter", "gitlab", "Example.java"], &temp.dir);
    assert_eq!(clean_gitlab.status.code(), Some(0), "{}", stderr(&clean_gitlab));
    assert_eq!(stdout(&clean_gitlab), "[]\n");
    assert_eq!(clean_gitlab.stderr.len(), 0);

    let clean_unix = robusta_in_dir(&["check", "--reporter", "unix", "Example.java"], &temp.dir);
    assert_eq!(clean_unix.status.code(), Some(0), "{}", stderr(&clean_unix));
    assert_eq!(clean_unix.stdout.len(), 0);
    assert_eq!(clean_unix.stderr.len(), 0);
}

/// A preview's document owns stdout, so the selected report moves to stderr
/// whole, in the same run, for the buffered formats as for the default one.
#[test]
fn a_preview_moves_every_report_to_stderr() {
    let temp = TempProject::new();
    temp.write("Example.java", "class  Example {}\n");

    let diff =
        robusta_in_dir(&["check", "--diff", "--reporter", "json", "Example.java"], &temp.dir);
    assert_eq!(diff.status.code(), Some(1), "{}", stderr(&diff));
    assert!(stdout(&diff).starts_with("--- Example.java\n+++ Example.java\n"), "{}", stdout(&diff));
    insta::assert_snapshot!(json_report(&stderr(&diff)), @r#"
    { "diagnostics": [{"message": "file is not formatted; run `robusta format --fix`","code": "format","severity": "error","filename": "Example.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]}],
                  "number_of_files": 1,
                  "number_of_rules": 5,
                  "threads_count": <measured>,
                  "start_time": <measured>
                }
    "#);

    for reporter in ["default", "gitlab", "unix", "agent", "stylish", "junit"] {
        for flag in ["--diff", "--list-different"] {
            let output =
                robusta_in_dir(&["check", flag, "--reporter", reporter, "Example.java"], &temp.dir);
            let (document, report) = (stdout(&output), stderr(&output));
            assert_eq!(output.status.code(), Some(1), "{reporter}/{flag}: {report}");
            if flag == "--diff" {
                assert!(document.contains("+class Example {}"), "{reporter}/{flag}: {document}");
            } else {
                assert_eq!(document, "Example.java\n", "{reporter}/{flag}");
            }
            assert!(!document.contains("Found "), "{reporter}/{flag}: {document}");
            let expected = if reporter == "default" { "Found 0 warnings" } else { "Example.java" };
            assert!(report.contains(expected), "{reporter}/{flag}: {report}");
        }
    }
}

/// A preview reports the findings its fixes would remove, at their place in
/// the file on disk. Only the default format leaves out the `format`
/// diagnostic, which it still counts.
#[test]
fn a_preview_reports_what_the_run_without_it_reports() {
    const FORMAT_DIAGNOSTIC: &str = concat!(
        "\n  x format: file is not formatted; run `robusta format --fix`\n",
        "   ,-[A.java:1:1]\n 1 | import java.util.List;\n   : ^\n 2 | import java.util.Map;\n   `----\n",
    );
    let unmeasured = |report: &str| {
        let (report, _) = report.split_once("Finished in ").unwrap_or((report, ""));
        json_report(report)
    };
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    unused-import: deny\n    unused-local-variable: deny\n",
    );
    // One import more than the baseline allows, so the run reports all three.
    temp.write("robusta-suppressions.json", r#"{"A.java":{"unused-import":{"count":2}}}"#);
    temp.write(
        "A.java",
        concat!(
            "import java.util.List;\nimport java.util.Map;\nimport java.util.Set;\n\n",
            "class A{int f(){int a=1;int b=a;return 1;}}\n",
        ),
    );

    for command in ["check", "lint"] {
        for reporter in REPORTERS {
            let args = [command, "--reporter", reporter, "A.java"];
            let run = robusta_in_dir(&args, &temp.dir);
            assert_eq!(run.status.code(), Some(1), "{args:?}: {}", stderr(&run));
            let mut expected = stdout(&run);
            if reporter == "default" {
                expected = expected.cow_replace(FORMAT_DIAGNOSTIC, "").into_owned();
            }
            for flag in ["--diff", "--list-different"] {
                let preview = robusta_in_dir(&[&args[..], &[flag]].concat(), &temp.dir);
                assert_eq!(preview.status.code(), Some(1), "{args:?}/{flag}");
                // The note on the baseline is on standard error in either run.
                let report = stderr(&preview).cow_replace(&stderr(&run), "").into_owned();
                assert_eq!(unmeasured(&report), unmeasured(&expected), "{args:?}/{flag}");
            }
        }
    }
}

#[test]
fn silent_preserves_previews_for_every_reporter() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: deny\n    broken-null-check: deny\n",
    );
    let baseline = "{}\n";
    let baseline_path = temp.write("robusta-suppressions.json", baseline);
    let source = "class  Example { long value = 1l; boolean f(String s) { return s == null && s.isEmpty(); } }\n";
    let file = temp.write("Example.java", source);
    let clean_source = "class Clean {}\n";
    let clean_file = temp.write("Clean.java", clean_source);

    for reporter in REPORTERS {
        for command in ["check", "format", "lint"] {
            for flag in ["--diff", "--list-different"] {
                let args = [command, flag, "--reporter", reporter, "Example.java"];
                let preview = robusta_in_dir(&args, &temp.dir);
                let silent = robusta_in_dir(&[&args[..], &["--silent"]].concat(), &temp.dir);
                assert_eq!(preview.status.code(), Some(1), "{args:?}: {}", stderr(&preview));
                assert_eq!(silent.status.code(), preview.status.code(), "{args:?}");
                assert!(!preview.stdout.is_empty(), "{args:?}");
                assert_eq!(silent.stdout, preview.stdout, "{args:?}");
                // The report keeps its closing output, without a finding.
                assert!(!stderr(&silent).contains("Example.java"), "{args:?}: {}", stderr(&silent));
                if flag == "--list-different" {
                    assert_eq!(stdout(&silent), "Example.java\n", "{args:?}");
                } else {
                    assert!(stdout(&silent).starts_with("--- Example.java\n+++ Example.java\n"));
                }

                let clean = robusta_in_dir(
                    &[command, flag, "--silent", "--reporter", reporter, "Clean.java"],
                    &temp.dir,
                );
                assert_eq!(clean.status.code(), Some(0), "{args:?}: {}", stderr(&clean));
                assert!(clean.stdout.is_empty(), "{args:?}: {}", stdout(&clean));
                assert!(!stderr(&clean).contains("Clean.java"), "{args:?}: {}", stderr(&clean));
                assert_eq!(std::fs::read(&file).unwrap(), source.as_bytes(), "{args:?}");
                assert_eq!(
                    std::fs::read(&clean_file).unwrap(),
                    clean_source.as_bytes(),
                    "{args:?}"
                );
                assert_eq!(std::fs::read(&baseline_path).unwrap(), baseline.as_bytes(), "{args:?}");
            }
        }
    }
}

/// A file the run cannot parse is reported like any other finding, so the
/// document still carries every other file's result instead of being discarded.
#[test]
fn machine_reporters_report_unparsable_files_beside_the_rest_of_the_run() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Good.java", "class Good { long value = 10l; }\n");
    temp.write("Broken.java", "class Broken { int ; }\n");

    for format in [
        "json",
        "checkstyle",
        "github",
        "gitlab",
        "azure-devops",
        "unix",
        "agent",
        "sarif",
        "stylish",
        "junit",
    ] {
        let output =
            robusta_in_dir(&["lint", "--reporter", format, "Broken.java", "Good.java"], &temp.dir);
        let document = stdout(&output);

        assert_eq!(output.status.code(), Some(1), "{format}: {}", stderr(&output));
        assert!(document.contains("expected a member name"), "{format}: {document}");
        assert!(
            document.contains("use uppercase `L` for the long literal suffix"),
            "{format}: {document}"
        );
        // The selected document owns the run's output; nothing is re-rendered
        // for a person on the side.
        assert!(output.stderr.is_empty(), "{format}: {}", stderr(&output));
    }
}

#[cfg(unix)]
#[test]
fn reports_identify_a_file_whose_name_holds_a_literal_backslash() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: warn\n");
    temp.write(r"src\A.java", "class A { long n = 1l; }\n");

    for (reporter, expected) in [
        ("default", r"[src\A.java:1:"),
        ("json", r#""filename": "src\\A.java""#),
        ("checkstyle", r#"<file name="src\A.java">"#),
        ("github", r"file=src\A.java,"),
        ("gitlab", r#""path": "src\\A.java""#),
        ("azure-devops", r"sourcepath=src\A.java;"),
        ("unix", r"src\A.java:1:"),
        ("agent", r"src\A.java:1:"),
        ("sarif", r#""uri": "src%5CA.java""#),
        ("stylish", r"src\A.java"),
        ("junit", r#"<testsuite name="src\A.java""#),
    ] {
        let output = robusta_in_dir(&["lint", "--reporter", reporter, r"src\A.java"], &temp.dir);
        let report = format!("{}{}", stdout(&output), stderr(&output));
        assert!(report.contains(expected), "{reporter}: {report}");
    }
}

/// A file the tool could not open is reported the same way, but as an error
/// against the file rather than a place inside it, and it outranks a parse
/// failure when the run picks its status.
#[cfg(unix)]
#[test]
fn an_unreadable_file_is_reported_as_a_positionless_finding() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Good.java", "class Good { long value = 10l; }\n");
    temp.write("Broken.java", "class Broken { int ; }\n");
    let locked = temp.write("Locked.java", "class Locked { int value; }\n");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
        .expect("failed to lock file");

    let machine = robusta_in_dir(&["lint", "--reporter", "unix", "."], &temp.dir);
    let human = robusta_in_dir(&["lint", "."], &temp.dir);

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644))
        .expect("failed to unlock file");

    // A tool-side failure outranks the source-side one, so the run exits 2.
    assert_eq!(machine.status.code(), Some(2), "{}", stderr(&machine));
    let document = stdout(&machine);
    assert!(document.contains("Locked.java:0:0: Locked.java: "), "{document}");
    assert!(document.contains("expected a member name"), "{document}");
    assert!(document.contains("use uppercase `L` for the long literal suffix"), "{document}");
    assert!(document.contains("3 problems"), "{document}");

    assert_eq!(human.status.code(), Some(2), "{}", stdout(&human));
    assert!(stderr(&machine).contains("Error: Locked.java: "));
    let rendered = stderr(&human);
    // No excerpt and no position: the failure is about the file, not a place
    // in it.
    assert!(rendered.contains("x Locked.java: "), "{rendered}");
    assert!(!rendered.contains("[Locked.java:"), "{rendered}");
    assert!(!stdout(&human).contains("Locked.java: "));
    assert!(stdout(&human).contains("Found 0 warnings and 3 errors."));
}

#[test]
fn file_read_failures_reach_stderr_without_corrupting_reports_or_previews() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    let source = "class Good { long value = 10l; }\n";
    let good = temp.write("Good.java", source);
    temp.write("Broken.java", "class Broken { int ; }\n");
    let locked = temp.write("Locked.java", "");
    std::fs::write(&locked, [0xff]).unwrap();
    let message = format!("Locked.java: {}", std::fs::read_to_string(&locked).unwrap_err());

    for command in ["check", "format", "lint"] {
        for reporter in REPORTERS {
            for mode in ["", "--diff", "--list-different"] {
                let mut args = vec![command, "--reporter", reporter];
                if !mode.is_empty() {
                    args.push(mode);
                }
                args.extend(["Locked.java", "Good.java", "Broken.java"]);
                let output = robusta_in_dir(&args, &temp.dir);
                let errors = stderr(&output);
                let document = stdout(&output);
                assert_eq!(output.status.code(), Some(2), "{args:?}: {errors}");
                let occurrences = if reporter == "junit" && !mode.is_empty() { 2 } else { 1 };
                assert_eq!(errors.matches(&message).count(), occurrences, "{args:?}: {errors}");
                let report = if mode.is_empty() { &document } else { &errors };
                assert!(report.contains("expected a member name"), "{args:?}: {report}");
                if reporter == "default" || !mode.is_empty() {
                    assert!(!document.contains("Locked.java"), "{args:?}: {document}");
                } else {
                    assert!(document.contains(&message), "{args:?}: {document}");
                    assert_eq!(errors, format!("Error: {message}\n"), "{args:?}");
                }
                if ["json", "gitlab", "sarif"].contains(&reporter) {
                    serde_json::from_str::<serde_json::Value>(report).expect("valid report JSON");
                }
                if mode == "--diff" {
                    assert!(document.starts_with("--- Good.java\n+++ Good.java\n"));
                } else if mode == "--list-different" {
                    assert_eq!(document, "Good.java\n");
                }

                args.push("--silent");
                let silent = robusta_in_dir(&args, &temp.dir);
                assert_eq!(silent.status.code(), Some(2), "{args:?}");
                for stream in [stdout(&silent), stderr(&silent)] {
                    assert!(!stream.contains("Locked.java"), "{args:?}: {stream}");
                    assert!(!stream.contains("Broken.java"), "{args:?}: {stream}");
                }
                if !mode.is_empty() {
                    assert_eq!(silent.stdout, output.stdout, "{args:?}");
                }
                assert_eq!(std::fs::read(&good).unwrap(), source.as_bytes());
                assert_eq!(std::fs::read(&locked).unwrap(), [0xff]);
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn write_failures_reach_stderr_and_preserve_source() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    let source = "class Example { long value = 10l; }\n";
    let file = temp.write("locked/Example.java", source);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    let mut results = Vec::new();
    for command in ["check", "format", "lint"] {
        for reporter in REPORTERS {
            for flag in ["--quiet", "--silent"] {
                let output = robusta_in_dir(
                    &[command, "--fix", "--reporter", reporter, flag, "locked/Example.java"],
                    &temp.dir,
                );
                results.push((command, reporter, flag, output));
            }
        }
    }

    for (command, reporter, flag, output) in results {
        let errors = stderr(&output);
        let document = stdout(&output);
        assert_eq!(output.status.code(), Some(2), "{command} {reporter} {flag}: {errors}");
        if flag == "--silent" {
            assert!(!document.contains("locked/Example.java"), "{document}");
            assert!(!errors.contains("locked/Example.java"), "{errors}");
        } else {
            assert_eq!(errors.matches("locked/Example.java: ").count(), 1, "{errors}");
            if reporter == "default" {
                assert!(!document.contains("locked/Example.java"), "{document}");
            } else {
                assert!(document.contains("locked/Example.java"), "{document}");
                assert!(errors.starts_with("Error: locked/Example.java: "), "{errors}");
            }
        }
        assert_eq!(std::fs::read(&file).unwrap(), source.as_bytes());
    }
}

/// Parse errors count as errors, not warnings, so they neither consume the
/// `--max-warnings` budget nor satisfy `--deny-warnings`.
#[test]
fn an_unparsable_file_counts_as_an_error_and_leaves_the_warning_budget_alone() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: warn\n");
    temp.write("Warned.java", "class Warned { long value = 10l; }\n");
    temp.write("Broken.java", "class Broken { int ; }\n");

    let budgeted = robusta_in_dir(&["lint", "--max-warnings", "1", "."], &temp.dir);
    let within = stdout(&budgeted);

    assert_eq!(budgeted.status.code(), Some(1), "{within}");
    assert!(within.contains("Found 1 warning and 1 error."), "{within}");
    assert!(budgeted.stderr.is_empty(), "{}", stderr(&budgeted));

    let over_budget = robusta_in_dir(&["lint", "--max-warnings", "0", "."], &temp.dir);

    assert_eq!(over_budget.status.code(), Some(1), "{}", stdout(&over_budget));
    assert!(stdout(&over_budget).contains("Exceeded maximum number of warnings. Found 1.\n"));
    assert!(over_budget.stderr.is_empty(), "{}", stderr(&over_budget));
}

/// An unformatted file is an error in the totals, a preview's included, and
/// the warning options leave it alone.
#[test]
fn an_unformatted_file_counts_as_an_error_and_leaves_the_warning_budget_alone() {
    let temp = TempProject::new();
    temp.write("src/A.java", "class A{}\n");
    temp.write("src/B.java", "class B{}\n");

    for reporter in ["default", "github", "azure-devops"] {
        for preview in [&[][..], &["--diff"], &["--list-different"]] {
            let args = ["format", "--max-warnings", "0", "--reporter", reporter, "src"];
            let output = robusta_in_dir(&[&args[..], preview].concat(), &temp.dir);
            assert_eq!(output.status.code(), Some(1), "{reporter}/{preview:?}");
            let report = if preview.is_empty() { stdout(&output) } else { stderr(&output) };
            assert!(
                report.contains("\nFound 0 warnings and 2 errors.\nFinished in "),
                "{reporter}/{preview:?}: {report}"
            );
        }
    }
}

#[test]
fn lint_fix_honors_machine_reporters() {
    let source = "class Example { long value = 10l; }\n";
    let temp = TempJava::new(source);
    std::fs::write(
        temp.dir.join("robusta.yaml"),
        "lint:\n  rules:\n    uppercase-long-suffix: warn\n",
    )
    .expect("failed to write config");

    let output = robusta_with_path(&["lint", "--fix", "--reporter", "json"], &temp.file);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    assert!(stdout(&output).contains("\"diagnostics\": []"));
    assert_eq!(
        std::fs::read_to_string(&temp.file).unwrap(),
        "class Example { long value = 10L; }\n"
    );
}

#[test]
fn formatting_only_machine_reports_use_the_shared_file_report_model() {
    let source = "class Example { int value ; }\n";
    let temp = TempJava::new(source);

    let output = robusta_with_path(&["format", "--reporter", "json"], &temp.file);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(output.stderr.len(), 0);
    let findings = json_findings(&stdout(&output));
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0]["code"], "format");
    assert_eq!(std::fs::read_to_string(&temp.file).unwrap(), source);
}

#[test]
fn formatting_verification_honors_quiet_silent_and_complete_machine_documents() {
    let source = "class Example { int value ; }\n";
    let temp = TempJava::new(source);

    let quiet = robusta_with_path(&["format", "--quiet"], &temp.file);
    assert_eq!(quiet.status.code(), Some(1), "{}", stderr(&quiet));
    assert!(stdout(&quiet).contains("x format: file is not formatted"), "{}", stdout(&quiet));
    assert!(quiet.stderr.is_empty(), "{}", stderr(&quiet));

    let silent = robusta_with_path(&["format", "--silent"], &temp.file);
    assert_eq!(silent.status.code(), Some(1), "{}", stderr(&silent));
    assert_eq!(stdout_without_summary(&silent), "");
    assert_eq!(silent.stderr.len(), 0);
    assert_eq!(std::fs::read_to_string(&temp.file).unwrap(), source);

    let project = TempProject::new();
    project.write("Good.java", source);
    project.write("Broken.java", "class Broken { int ; }\n");
    let machine =
        robusta_in_dir(&["format", "--reporter", "json", "Good.java", "Broken.java"], &project.dir);
    assert_eq!(machine.status.code(), Some(1));
    // The file that never parsed has no formatting state to report.
    insta::assert_snapshot!(json_report(&stdout(&machine)), @r#"
    { "diagnostics": [{"message": "expected a member name","severity": "error","filename": "Broken.java","labels": [{"label": "a member name expected here","span": {"offset": 19,"length": 1,"line": 1,"column": 20}}]},
    {"message": "file is not formatted; run `robusta format --fix`","code": "format","severity": "error","filename": "Good.java","labels": [{"span": {"offset": 0,"length": 0,"line": 1,"column": 1}}]}],
                  "number_of_files": 2,
                  "number_of_rules": null,
                  "threads_count": <measured>,
                  "start_time": <measured>
                }
    "#);
}

#[test]
fn aggregate_fix_writes_valid_partial_improvements_through_every_reporter() {
    let source = "class Example { void f() { long value=10l; use(value); int stale=1+2; } }\n";
    for reporter in REPORTERS {
        let temp = TempJava::new(source);
        std::fs::write(
            temp.dir.join("robusta.yaml"),
            concat!(
                "lint:\n  rules:\n",
                "    uppercase-long-suffix: warn\n",
                "    unused-local-variable: warn\n",
            ),
        )
        .expect("failed to write config");

        let output = robusta_with_path(&["check", "--fix", "--reporter", reporter], &temp.file);

        let report = stdout(&output);
        assert_eq!(output.status.code(), Some(0), "{reporter}: {report}");
        assert!(report.contains("unused-local-variable"), "{reporter}: {report}");
        assert!(output.stderr.is_empty(), "{reporter}: {}", stderr(&output));
        let written = std::fs::read_to_string(&temp.file).unwrap();
        assert!(written.contains("10L"), "{reporter}: {written}");
        assert!(!written.contains("10l"), "{reporter}: {written}");
    }
}

#[test]
fn run_summary_reports_totals_files_rules_and_threads_per_command() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  categories:\n    correctness: allow\n  rules:\n    modifier-order: warn\n    uppercase-long-suffix: deny\n",
    );
    temp.write("Example.java", "class Example {\n  static public long value = 10l;\n}\n");

    // One file, one warning, one error: every singular form at once.
    let lint = robusta_in_dir(&["lint", "--threads", "1", "Example.java"], &temp.dir);
    assert_eq!(lint.status.code(), Some(1), "{}", stderr(&lint));
    insta::assert_snapshot!(run_summary(&lint), @"

    Found 1 warning and 1 error.
    Finished in <time> on 1 file with 2 rules using 1 threads.
    ");

    // `check` runs the same rule set and adds the formatting verification.
    let check = robusta_in_dir(&["check", "--threads", "1", "Example.java"], &temp.dir);
    assert_eq!(check.status.code(), Some(1), "{}", stderr(&check));
    insta::assert_snapshot!(run_summary(&check), @"

    Found 1 warning and 1 error.
    Finished in <time> on 1 file with 2 rules using 1 threads.
    ");

    // `format` runs no rules, so the clause is dropped, and its totals stay at
    // zero however many findings the lint scopes reported.
    let format = robusta_in_dir(&["format", "--threads", "1", "Example.java"], &temp.dir);
    assert_eq!(format.status.code(), Some(0), "{}", stderr(&format));
    insta::assert_snapshot!(run_summary(&format), @"
    Found 0 warnings and 0 errors.
    Finished in <time> on 1 file using 1 threads.
    ");
}

#[test]
fn run_summary_pluralizes_files_and_counts_a_clean_multi_file_run() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  categories:\n    correctness: allow\n  rules:\n    uppercase-long-suffix: deny\n",
    );
    temp.write("src/First.java", "class First {\n    long value = 10L;\n}\n");
    temp.write("src/Second.java", "class Second {\n    long value = 20L;\n}\n");

    let output = robusta_in_dir(&["lint", "--threads", "1", "src"], &temp.dir);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    insta::assert_snapshot!(run_summary(&output), @"
    Found 0 warnings and 0 errors.
    Finished in <time> on 2 files with 1 rules using 1 threads.
    ");
}

/// The summary is present exactly when a run went worst, and its file total
/// counts a file that failed as a file the run processed.
#[test]
fn run_summary_closes_a_run_that_could_not_process_every_file() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  categories:\n    correctness: allow\n  rules:\n    uppercase-long-suffix: deny\n",
    );
    temp.write("src/Broken.java", "class Broken { int ; }\n");
    temp.write("src/Good.java", "class Good {\n    long value = 10L;\n}\n");

    let output = robusta_in_dir(&["lint", "--threads", "1", "src"], &temp.dir);

    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    insta::assert_snapshot!(run_summary(&output), @"

    Found 0 warnings and 1 error.
    Finished in <time> on 2 files with 1 rules using 1 threads.
    ");
}

#[test]
fn run_summary_drops_the_rule_clause_when_nested_configs_disagree() {
    let temp = TempProject::new();
    temp.write("first/robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: warn\n");
    temp.write("first/First.java", "class First {\n    long value = 10L;\n}\n");
    temp.write(
        "second/robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: warn\n    modifier-order: warn\n",
    );
    temp.write("second/Second.java", "class Second {\n    long value = 20L;\n}\n");

    let output = robusta_in_dir(&["lint", "--threads", "1", "."], &temp.dir);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    insta::assert_snapshot!(run_summary(&output), @"
    Found 0 warnings and 0 errors.
    Finished in <time> on 2 files using 1 threads.
    ");
}

#[test]
fn warning_controls_keep_the_run_summary_and_its_counts() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  categories:\n    correctness: allow\n  rules:\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example {\n    static public int value;\n}\n");

    // `--quiet` filters the finding out of the stream, never out of the counts.
    let quiet = robusta_in_dir(&["lint", "--quiet", "--threads", "1", "Example.java"], &temp.dir);
    assert_eq!(quiet.status.code(), Some(0), "{}", stdout(&quiet));
    assert!(!stdout(&quiet).contains("modifier-order:"));
    assert!(quiet.stderr.is_empty(), "{}", stderr(&quiet));
    insta::assert_snapshot!(run_summary(&quiet), @"

    Found 1 warning and 0 errors.
    Finished in <time> on 1 file with 1 rules using 1 threads.
    ");

    // An exceeded warning budget is stated after the totals.
    let exceeded = robusta_in_dir(
        &["lint", "--max-warnings", "0", "--threads", "1", "Example.java"],
        &temp.dir,
    );
    assert_eq!(exceeded.status.code(), Some(1));
    insta::assert_snapshot!(run_summary(&exceeded), @"

    Found 1 warning and 0 errors.
    Exceeded maximum number of warnings. Found 1.
    Finished in <time> on 1 file with 1 rules using 1 threads.
    ");
    assert!(exceeded.stderr.is_empty(), "{}", stderr(&exceeded));

    // `--silent` hides the finding, not the summary.
    let silent = robusta_in_dir(
        &["lint", "--silent", "--max-warnings", "0", "--threads", "1", "Example.java"],
        &temp.dir,
    );
    assert_eq!(silent.status.code(), Some(1));
    assert_eq!(stdout_without_summary(&silent), "");
    insta::assert_snapshot!(run_summary(&silent), @"

    Found 1 warning and 0 errors.
    Exceeded maximum number of warnings. Found 1.
    Finished in <time> on 1 file with 1 rules using 1 threads.
    ");
    assert!(silent.stderr.is_empty(), "{}", stderr(&silent));
}

#[test]
fn machine_reporters_emit_no_run_summary_on_either_stream() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: deny\n");
    temp.write("Example.java", "class Example { long value = 10l; }\n");

    for reporter in ["json", "checkstyle", "gitlab", "unix", "agent", "sarif", "stylish", "junit"] {
        let output = robusta_in_dir(&["lint", "--reporter", reporter, "Example.java"], &temp.dir);

        assert_eq!(output.status.code(), Some(1), "{reporter}");
        assert!(output.stderr.is_empty(), "{reporter}: {}", stderr(&output));
        assert!(!stdout(&output).contains("Finished in "), "{reporter}: {}", stdout(&output));
        assert!(!stdout(&output).contains("Found 1 warning"), "{reporter}: {}", stdout(&output));
    }
}

/// The workflow-command formats close the run as the default reporter does,
/// after their annotations and under `--silent` without them.
#[test]
fn workflow_command_reporters_close_with_the_run_summary() {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        "lint:\n  categories:\n    correctness: allow\n  rules:\n    modifier-order: warn\n",
    );
    temp.write("Example.java", "class Example {\n    static public int value;\n}\n");

    for reporter in ["github", "azure-devops"] {
        let args = ["lint", "--reporter", reporter, "--max-warnings", "0", "--threads", "1"];
        let output = robusta_in_dir(&[&args[..], &["Example.java"]].concat(), &temp.dir);
        assert_eq!(output.status.code(), Some(1), "{reporter}: {}", stderr(&output));
        assert!(stdout_without_summary(&output).contains("modifier-order"), "{reporter}");
        assert!(output.stderr.is_empty(), "{reporter}: {}", stderr(&output));

        let silent =
            robusta_in_dir(&[&args[..], &["--silent", "Example.java"]].concat(), &temp.dir);
        assert_eq!(silent.status.code(), Some(1), "{reporter}");
        assert_eq!(stdout_without_summary(&silent), "", "{reporter}");
        assert_eq!(
            run_summary(&silent),
            concat!(
                "\nFound 1 warning and 0 errors.\n",
                "Exceeded maximum number of warnings. Found 1.\n",
                "Finished in <time> on 1 file with 1 rules using 1 threads.\n",
            ),
            "{reporter}"
        );
        assert_eq!(run_summary(&silent), run_summary(&output), "{reporter}");
        assert!(silent.stderr.is_empty(), "{reporter}: {}", stderr(&silent));
    }
}

/// A document format keeps its document under `--silent`, with no finding in
/// it, and leaves the `--max-warnings` verdict to the exit status.
#[test]
fn silent_document_reporters_write_an_empty_document() {
    let temp = TempProject::new();
    temp.write("robusta.yaml", "lint:\n  rules:\n    modifier-order: warn\n");
    temp.write("Example.java", "class Example {\n    static public int value;\n}\n");

    let silent = robusta_in_dir(
        &["lint", "--reporter", "json", "--silent", "--max-warnings", "0", "Example.java"],
        &temp.dir,
    );
    assert_eq!(silent.status.code(), Some(1), "{}", stderr(&silent));
    assert!(silent.stderr.is_empty(), "{}", stderr(&silent));
    insta::assert_snapshot!(json_report(&stdout(&silent)), @r#"
    { "diagnostics": [],
                  "number_of_files": 1,
                  "number_of_rules": 6,
                  "threads_count": <measured>,
                  "start_time": <measured>
                }
    "#);
}
