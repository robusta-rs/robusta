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

/// A file of each kind: one that does not parse, one without a finding, one
/// with a warning, an error and a layout to correct, and one that is not text.
fn project_with_every_diagnostic() -> TempProject {
    let temp = TempProject::new();
    temp.write(
        "robusta.yaml",
        concat!(
            "lint:\n  categories:\n    correctness: allow\n",
            "  rules:\n    modifier-order: warn\n    uppercase-long-suffix: deny\n",
        ),
    );
    temp.write("Broken.java", "class Broken { int ; }\n");
    temp.write("Clean.java", "class Clean {}\n");
    temp.write("Example.java", "class Example {\n  static\n  public long value = 10l;\n}\n");
    std::fs::write(temp.dir.join("Latin1.java"), b"// caf\xe9\n").unwrap();
    temp
}

#[test]
fn each_reporter_reports_every_kind_of_diagnostic() {
    let temp = project_with_every_diagnostic();
    for reporter in REPORTERS {
        let args = ["check", "--threads", "1", "--reporter", reporter, "."];
        let output = robusta_in_dir(&args, &temp.dir);
        assert_eq!(output.status.code(), Some(2), "{reporter}: {}", stderr(&output));
        let report = format!("{}{}", stdout_without_summary(&output), run_summary(&output));
        let report = json_report(&report);
        let report = report.cow_replace(env!("CARGO_PKG_VERSION"), "<version>");
        let streams = format!("{report}\nstderr:\n{}", stderr(&output));
        insta::assert_snapshot!(reporter, streams);
    }
}

/// `--silent` leaves the report of a clean run, and the totals, exit status and
/// preview of the run without it.
#[test]
fn silent_leaves_out_only_the_diagnostics() {
    let temp = project_with_every_diagnostic();
    let clean = TempProject::new();
    for name in ["A.java", "B.java", "C.java", "D.java"] {
        clean.write(name, "class Clean {}\n");
    }
    clean.write("robusta.yaml", &std::fs::read_to_string(temp.dir.join("robusta.yaml")).unwrap());

    for reporter in REPORTERS {
        let args = ["check", "--max-warnings", "0", "--reporter", reporter, "."];
        let clean = robusta_in_dir(&args, &clean.dir);
        assert_eq!(clean.status.code(), Some(0), "{reporter}: {}", stderr(&clean));
        let run = robusta_in_dir(&args, &temp.dir);
        let silent = robusta_in_dir(&[&args[..], &["--silent"]].concat(), &temp.dir);
        assert_eq!(silent.status, run.status, "{reporter}");
        assert!(silent.stderr.is_empty(), "{reporter}: {}", stderr(&silent));
        assert_eq!(run_summary(&silent), run_summary(&run), "{reporter}");
        assert_eq!(
            json_report(&stdout_without_summary(&silent)),
            json_report(&stdout_without_summary(&clean)),
            "{reporter}"
        );
    }

    for flag in ["--diff", "--list-different"] {
        let run = robusta_in_dir(&["check", flag, "."], &temp.dir);
        let silent = robusta_in_dir(&["check", flag, "--silent", "."], &temp.dir);
        assert_eq!(silent.status, run.status, "{flag}");
        assert_eq!(stdout(&silent), stdout(&run), "{flag}");
        assert!(!stdout(&silent).contains("Clean.java"), "{flag}: {}", stdout(&silent));
        assert!(!stderr(&silent).contains(".java"), "{flag}: {}", stderr(&silent));
    }
}

#[test]
fn quiet_leaves_warnings_out_of_the_report_and_in_the_totals() {
    let temp = project_with_every_diagnostic();
    let args = ["lint", "--quiet", "--max-warnings", "0", "--threads", "1", "Example.java"];
    let output = robusta_in_dir(&args, &temp.dir);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(output.stderr.is_empty(), "{}", stderr(&output));
    insta::assert_snapshot!(stdout_without_summary(&output), @"

     x uppercase-long-suffix: use uppercase `L` for the long literal suffix
      ,-[Example.java:3:25]
    2 |   static
    3 |   public long value = 10l;
      :                         ^
    4 | }
      `----
     help: Replace the lowercase suffix with `L`.
    ");
    insta::assert_snapshot!(run_summary(&output), @"

    Found 1 warning and 1 error.
    Exceeded maximum number of warnings. Found 1.
    Finished in <time> on 1 file with 2 rules using 1 threads.
    ");
}

#[test]
fn reporter_defaults_to_the_execution_environment() {
    let temp = TempJava::new("class Example{int value;}\n");
    let (agent, github) = (("AI_AGENT", "audit"), ("GITHUB_ACTIONS", "true"));
    for (env, named, reporter) in [
        (&[][..], &[][..], "default"),
        (&[agent], &[], "agent"),
        (&[github], &[], "github"),
        (&[agent, github], &[], "agent"),
        (&[("AI_AGENT", ""), ("GITHUB_ACTIONS", "false")], &[], "default"),
        (&[agent, github], &["--reporter", "json"], "json"),
    ] {
        let run = |reporter: &[&str], env: &[_]| {
            let args = [&["format"], reporter, &["Example.java"]].concat();
            let output = robusta_in_dir_with_env(&args, &temp.dir, env);
            assert_eq!(output.status.code(), Some(1), "{args:?} {env:?}: {}", stderr(&output));
            json_report(&stdout_without_summary(&output))
        };
        assert_eq!(run(named, env), run(&["--reporter", reporter], &[]), "{env:?}");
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
        ("deny-warnings: true", &["--quiet"][..], 1, false),
        ("max-warnings: 0", &["--silent"][..], 1, true),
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

    let args = ["lint", "--color", "always", "--reporter", "stylish", "Example.java"];
    let stylish = robusta_in_dir(&args, &temp.dir);
    assert!(stdout(&stylish).contains("\x1b["), "{}", stdout(&stylish));
    let always = lint("always", &[("NO_COLOR", "1")]);
    assert_eq!(always, lint("auto", &[("FORCE_COLOR", "1")]));

    // `NO_COLOR` that is not empty leaves the color out even where it is forced.
    for env in [("CI", "true"), ("FORCE_COLOR", "1")] {
        assert_eq!(lint("auto", &[env, ("NO_COLOR", "1")]), never, "{env:?}");
        assert_eq!(lint("auto", &[env, ("NO_COLOR", "")]), lint("auto", &[env]), "{env:?}");
    }
}

#[test]
fn an_unknown_reporter_is_rejected() {
    let temp = TempProject::new();
    let output = robusta_in_dir(&["lint", "--reporter", "GitLab", "."], &temp.dir);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty(), "{}", stdout(&output));
    assert!(stderr(&output).contains("unknown reporter `GitLab`"), "{}", stderr(&output));
}

#[test]
fn the_gitlab_reporter_reports_paths_relative_to_the_repository_root() {
    let temp = TempProject::new();
    std::fs::create_dir(temp.dir.join(".git")).expect("failed to create .git dir");
    temp.write("modules/core/Example.java", "class Example { int value; }\n");

    let nested = temp.dir.join("modules").join("core");
    let output = robusta_in_dir(&["check", "--reporter", "gitlab", "Example.java"], &nested);
    let report = stdout(&output);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(report.contains(r#""path": "modules/core/Example.java""#), "{report}");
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

    for command in ["check", "format", "lint"] {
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
                if flag == "--diff" {
                    let diff = stdout(&preview);
                    assert!(diff.starts_with("--- A.java\n+++ A.java\n@@ "), "{args:?}: {diff}");
                } else {
                    assert_eq!(stdout(&preview), "A.java\n", "{args:?}");
                }
            }
        }
    }
}

/// The report of a preview is on standard error, so no line beside it repeats
/// the failure.
#[test]
fn a_preview_names_a_failed_file_once() {
    let temp = project_with_every_diagnostic();
    for reporter in ["default", "json"] {
        let args = ["check", "--list-different", "--reporter", reporter, "."];
        let output = robusta_in_dir(&args, &temp.dir);
        assert_eq!(output.status.code(), Some(2), "{reporter}: {}", stderr(&output));
        assert_eq!(stdout(&output), "Example.java\n", "{reporter}");
        let report = stderr(&output);
        assert_eq!(report.matches("Latin1.java: ").count(), 1, "{reporter}: {report}");
        assert!(report.contains("expected a member name"), "{reporter}: {report}");
    }
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_or_written_is_reported_and_kept() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempProject::new();
    let source = "class  Example {}\n";
    let files = [("Unreadable.java", 0o000), ("Unwritable.java", 0o444)].map(|(name, mode)| {
        let file = temp.write(name, source);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        file
    });

    let output = robusta_in_dir(&["check", "--fix", "."], &temp.dir);

    assert_eq!(output.status.code(), Some(2), "{}", stdout(&output));
    for file in files {
        let failure = format!("x {}: ", file.file_name().unwrap().display());
        assert!(stderr(&output).contains(&failure), "{failure}: {}", stderr(&output));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), source);
    }
}

#[test]
fn run_summary_drops_the_rule_clause_where_files_have_no_one_count() {
    let temp = TempProject::new();
    temp.write("first/robusta.yaml", "lint:\n  rules:\n    uppercase-long-suffix: warn\n");
    temp.write("first/First.java", "class First {\n  long value = 10L;\n}\n");
    temp.write(
        "second/robusta.yaml",
        "lint:\n  rules:\n    uppercase-long-suffix: warn\n    modifier-order: warn\n",
    );
    temp.write("second/Second.java", "class Second {\n  long value = 20L;\n}\n");

    // Nested configurations that disagree, and a command that runs no rule.
    for args in [["lint", "--threads", "1", "."], ["format", "--threads", "1", "first"]] {
        let output = robusta_in_dir(&args, &temp.dir);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {}", stderr(&output));
        let summary = run_summary(&output);
        assert!(summary.starts_with("Found 0 warnings and 0 errors.\n"), "{args:?}: {summary}");
        assert!(summary.ends_with(" using 1 threads.\n"), "{args:?}: {summary}");
        assert!(!summary.contains("rules"), "{args:?}: {summary}");
    }
}
