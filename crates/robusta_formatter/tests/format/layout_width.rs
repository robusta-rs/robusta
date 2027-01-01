//! Line breaking, display width, and compact layout.

use insta::assert_snapshot;
use robusta_formatter::{IndentStyle, Options};

use crate::fixtures::{
    assert_examples_print_as_shown, check_contract_at_widths_and_modes,
    check_formatter_contract_with_options, format_source as fmt,
    format_source_with_options as fmt_with_options, format_stable, format_stable_with_options,
    indent_width, line_width,
};

#[test]
fn enhanced_for_wraps_with_its_colon_before_a_line_comment() {
    let source = "class A { void f() { for (String value /* before */ : /* after */ allValuesFromRequest) {} \
                  for (String value // before\n: // after\nallValuesFromRequest) {} } }";
    let options = Options { line_width: line_width(56), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void f() {
        for (String value /* before */ :
            /* after */ allValuesFromRequest) {}
        for (String value : // before
            // after
            allValuesFromRequest) {}
      }
    }
    ");
}

#[test]
fn multi_catch_wraps_around_union_comments() {
    let source = "class A { void f() { try {} catch (FirstException /* before */ | /* after */ SecondException e) {} \
                  try {} catch (FirstException // before\n| // after\nSecondException e) {} } }";
    let options = Options { line_width: line_width(64), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void f() {
        try {} catch (FirstException /* before */
            | /* after */ SecondException e) {}
        try {} catch (FirstException // before
            // after
            | SecondException e) {}
      }
    }
    ");
}

#[test]
fn long_array_initializers_break_one_per_line() {
    let source = "class C { String[] names = {firstExtremelyLongElementValueName, \
                  secondExtremelyLongElementValueName, thirdExtremelyLongElementValueName}; }";
    assert_snapshot!(fmt(source), @"
    class C {
      String[] names = {
        firstExtremelyLongElementValueName,
        secondExtremelyLongElementValueName,
        thirdExtremelyLongElementValueName,
      };
    }
    ");
}

#[test]
fn long_array_initializers_keep_trailing_commas_when_broken() {
    let source = "class C { String[] names = {firstExtremelyLongElementValueName, \
                  secondExtremelyLongElementValueName, thirdExtremelyLongElementValueName,}; }";
    assert_snapshot!(fmt(source), @"
    class C {
      String[] names = {
        firstExtremelyLongElementValueName,
        secondExtremelyLongElementValueName,
        thirdExtremelyLongElementValueName,
      };
    }
    ");
}

#[test]
fn blank_lines_between_array_elements_break_the_list() {
    let source = "@A({first,\n\nsecond}) class C { String[] names = {first,\n\nsecond}; \
                  int[] numbers = {1, 2,\n\n\n3, 4}; \
                  String[] commented = {first,\n\n// c\nsecond}; }";
    assert_snapshot!(fmt(source), @"
    @A({
      first,

      second,
    })
    class C {
      String[] names = {
        first,

        second,
      };
      int[] numbers = {
        1, 2,

        3, 4,
      };
      String[] commented = {
        first,

        // c
        second,
      };
    }
    ");
}

#[test]
fn array_initializers_keep_the_rows_of_their_source() {
    let source = "float[] shortMiddle = {
    1, 0, 0,
    0, 1,
    0, 0, 1,
};

float[] identity = {
    1, 0, 0,
    0, 1, 0,
    0, 0, 1,
};

int[] codes = {
    10000, 10001, 10002, 10003, 10004, 10005, 10006, 10007,
    10008, 10009, 10010, 10011, 10012, 10013, 10014, 10015,
    10016, 10017,
};

void main() {}
";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    float[] shortMiddle = {1, 0, 0, 0, 1, 0, 0, 1};

    float[] identity = {
      1, 0, 0,
      0, 1, 0,
      0, 0, 1,
    };

    int[] codes = {
      10000, 10001, 10002, 10003, 10004, 10005, 10006,
      10007, 10008, 10009, 10010, 10011, 10012, 10013,
      10014, 10015, 10016, 10017,
    };

    void main() {}
    ");
}

#[test]
fn array_initializers_of_numbers_lay_out_their_rows_as_without_a_comment_after_the_opening_brace() {
    let source = "float[] identity = { // no rotation
    1, 0, 0,
    0, 1, 0,
    0, 0, 1,
};

int[] codes = { // the codes
    10000, 10001, 10002, 10003, 10004, 10005, 10006, 10007,
    10008, 10009, 10010, 10011, 10012, 10013, 10014, 10015,
    10016, 10017,
};

void main() {}
";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    float[] identity = { // no rotation
      1, 0, 0,
      0, 1, 0,
      0, 0, 1,
    };

    int[] codes = { // the codes
      10000, 10001, 10002, 10003, 10004, 10005, 10006,
      10007, 10008, 10009, 10010, 10011, 10012, 10013,
      10014, 10015, 10016, 10017,
    };

    void main() {}
    ");
}

#[test]
fn array_initializers_of_numbers_break_after_a_comment_even_if_they_fit_on_one_line() {
    let source = "@X({ // ids
    100000, 200000, 300000, 4000000,
    3, 4, 5, 6,
})
class A {}

@X({
    100000, 200000, 300000, 4000000,
    3, 4, 5, 6,
})
class B {}
";
    let options = Options {
        line_width: line_width(50),
        indent_width: indent_width(24),
        ..Options::default()
    };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    @X({ // ids
                            100000, 200000, 300000,
                            4000000, 3, 4, 5, 6,
    })
    class A {}

    @X({100000, 200000, 300000, 4000000, 3, 4, 5, 6})
    class B {}
    ");
}

#[test]
fn array_initializers_of_numbers_keep_their_rows_whatever_follows_the_closing_brace() {
    let source = "class A { int total = sum(new int[] {
      1, 2,
      3, 4
    }) /* the units each depot reports for the region */ - 1; }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      int total = sum(new int[] {
        1, 2,
        3, 4,
      }) /* the units each depot reports for the region */
        - 1;
    }
    ");
}

#[test]
fn array_initializer_rows_hold_items_of_any_kind_and_can_end_short() {
    let source = "int[] signs = {
    1, -2, 3,
    -4, 5, 6,
    7,
};

Object[] firstKinds = {
    a, 1,
    b(), 2,
    c, 3,
};

Object[] laterKinds = {
    a, 1,
    b, 2,
    c, d,
    e, f,
};

void main() {}
";
    assert_snapshot!(fmt(source), @"
    int[] signs = {
      1, -2, 3,
      -4, 5, 6,
      7,
    };

    Object[] firstKinds = {
      a, 1,
      b(), 2,
      c, 3,
    };

    Object[] laterKinds = {
      a, 1,
      b, 2,
      c, d,
      e, f,
    };

    void main() {}
    ");
}

#[test]
fn no_array_initializer_keeps_rows_at_an_indent_width_of_0() {
    let source = "float[] identity = {
    1, 0, 0,
    0, 1, 0,
    0, 0, 1,
};

void main() {}
";
    let options = Options { indent_width: indent_width(0), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    float[] identity = {1, 0, 0, 0, 1, 0, 0, 0, 1};

    void main() {}
    ");
}

#[test]
fn array_initializers_without_rows_break_as_lists() {
    // Each list fails one step: its first element does not start a line, an
    // element starts left of the first, its rows hold one element, or its two
    // rows differ in length.
    let source = "class C {
  int[] sameLine = {1, 0,
                    0, 1};
  int[] leftOfFirst = {
       0, 5,
      -1, 0,
  };
  Object[] single = {
      first,
      second,
  };
  int[] twoRows = {
      1, 0, 0,
      0, 1,
  };
}";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      int[] sameLine = {1, 0, 0, 1};
      int[] leftOfFirst = {0, 5, -1, 0};
      Object[] single = {first, second};
      int[] twoRows = {1, 0, 0, 0, 1};
    }
    ");
}

#[test]
fn a_row_that_does_not_fit_fills_its_lines() {
    let source = r#"class C {
  String[] pairs = {
      "COLLECTOR_OTLP_ENABLED", "true",

      "SPAN_STORAGE_TYPE_FOR_THE_TRACE_COLLECTOR", "badger",
      "LOG_LEVEL", "debug",
  };
  Object[][] nested = {
      new int[] {1, 2}, new int[] {3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13},
      new int[] {1}, new int[] {2},
  };
}"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      String[] pairs = {
        "COLLECTOR_OTLP_ENABLED", "true",

        "SPAN_STORAGE_TYPE_FOR_THE_TRACE_COLLECTOR",
          "badger",
        "LOG_LEVEL", "debug",
      };
      Object[][] nested = {
        new int[] {1, 2},
          new int[] {
            3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13,
          },
        new int[] {1}, new int[] {2},
      };
    }
    "#);
}

#[test]
fn comments_in_array_initializer_rows_keep_their_places() {
    let source = r#"@SuppressWarnings({
    "unchecked", "rawtypes", // generic arrays
    "serial", "deprecation",
})
class C {
  static final byte[] TABLE = {
      // header
      0x00, 0x01, // first
      0x02, 0x03, /* second */
      // third
      0x04, 0x05,
      /* end */
  };
  static final String[] NAMES = {
      "gregorian", "Gregorian",
      "julian", "JulianCalendar",
      /*
      "hebrew", "HebrewCalendar",
      */
  };
}"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    @SuppressWarnings({
      "unchecked", "rawtypes", // generic arrays
      "serial", "deprecation",
    })
    class C {
      static final byte[] TABLE = {
        // header
        0x00, 0x01, // first
        0x02, 0x03 /* second */,
        // third
        0x04, 0x05,
        /* end */
      };
      static final String[] NAMES = {
        "gregorian", "Gregorian",
        "julian", "JulianCalendar",
        /*
          "hebrew", "HebrewCalendar",
          */
      };
    }
    "#);
}

#[test]
fn a_comment_before_an_item_on_its_line_starts_its_row() {
    let source = "class A { char[] escapes = {
        /* a */ 0x61, 0x07,
        /* b */ /* c */ 0x62, 0x08,
      }; char[] none = {
        /* d
         */ 0x61, 0x07,
        0x62, 0x08,
      }; void m() {
        g(
            options.cleanup(),
            /* unused= */ false,
            options.order(),
            /* sort= */ false);
      } }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      char[] escapes = {
        /* a */ 0x61, 0x07,
        /* b */ /* c */ 0x62, 0x08,
      };
      char[] none = {
        /* d
         */ 0x61, 0x07, 0x62, 0x08,
      };

      void m() {
        g(
          options.cleanup(),
          /* unused= */ false,
          options.order(),
          /* sort= */ false
        );
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn argument_lists_keep_the_rows_of_their_source() {
    let source = r#"void main() {
  camera.lookAt(0, 0, 10,
                0, 0, 0,
                0, 1, 0);

  light.lookAt(
       0, 5, 0,
      -1, 0, 0,
       0, 1, 0);

  Map<String, Object> order = Map.of(
      "name", name,
      "age", 3,
      "city", city());

  Map<String, String> env = Map.of(
      "COLLECTOR_OTLP_ENABLED", "true",

      "SPAN_STORAGE_TYPE_FOR_THE_TRACE_COLLECTOR", "badger");

  Map<String, Handler> handlers = Map.of(
      "start", event -> {
        log(event);
        start(event);
      },
      "stop", event -> stop(event));
}
"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    void main() {
      camera.lookAt(0, 0, 10, 0, 0, 0, 0, 1, 0);

      light.lookAt(0, 5, 0, -1, 0, 0, 0, 1, 0);

      Map<String, Object> order = Map.of(
        "name", name,
        "age", 3,
        "city", city()
      );

      Map<String, String> env = Map.of(
        "COLLECTOR_OTLP_ENABLED", "true",

        "SPAN_STORAGE_TYPE_FOR_THE_TRACE_COLLECTOR",
          "badger"
      );

      Map<String, Handler> handlers = Map.of(
        "start", event -> {
          log(event);
          start(event);
        },
        "stop", event -> stop(event)
      );
    }
    "#);
}

#[test]
fn argument_lists_keep_rows_of_any_length() {
    // Rows of three, a short last row, and a row of three that does not fit,
    // which fills its lines. An annotation's pairs are not arguments and keep
    // no rows.
    let source = r#"@Mapping(
    source = "a", target = "b",
    method = "c", order = "d")
class C {
  void f() {
    transform(
        1, 0, 0,
        0, 1, 0);
    Map.of(
        "a", 1,
        "b", 2,
        "c");
    Map.of(
        "a", 1,
        "b", 2);
    columns(
        "aVeryLongColumnNameThatTakesRoom", "aLongerType", "notNull",
        "id", "int", "key");
  }
}"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    @Mapping(
      source = "a",
      target = "b",
      method = "c",
      order = "d"
    )
    class C {
      void f() {
        transform(
          1, 0, 0,
          0, 1, 0
        );
        Map.of(
          "a", 1,
          "b", 2,
          "c"
        );
        Map.of(
          "a", 1,
          "b", 2
        );
        columns(
          "aVeryLongColumnNameThatTakesRoom",
            "aLongerType", "notNull",
          "id", "int", "key"
        );
      }
    }
    "#);
}

#[test]
fn no_argument_list_keeps_rows_at_an_indent_width_of_0() {
    let source = "void main() {
  Map.of(
      \"a\", 1,
      \"b\", 2);
}
";
    let options = Options { indent_width: indent_width(0), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    void main() {
    Map.of("a", 1, "b", 2);
    }
    "#);
}

#[test]
fn argument_rows_break_inside_a_grouped_argument_as_a_list_does() {
    // As a list of its arguments: a block lambda, an anonymous class, or an
    // array that does not fit on a line of its own breaks inside, first or
    // last, in a row of two or three or a short last row; a lambda whose
    // parameters would break, or an array that fits on a line of its own,
    // takes the row's next line; a lambda's expression body starts below its
    // `->` where that fits; and a blank line inside a row stays.
    let source = r#"class C {
  void f() {
    first(
        () -> {
          run();
        }, "a",
        () -> {
          stop();
        }, "b");
    anonymous(
        "a", new Runnable() {
          public void run() {}
        },
        "b", new Runnable() {
          public void run() {}
        });
    signatures(
        "aVeryLongKeyNameThatTakesRoomAndMore", (VeryLongParameterTypeName event) -> {
          log(event);
        },
        "b", e -> {});
    arrays(
        "aVeryLongKeyName", new int[] {1, 2, 3, 4, 5, 6, 7, 8, 9},
        "regions", new String[] {"north", "south", "east", "west", "central"},
        "b", new int[] {1});
    bodies(
        "aVeryLongKeyNameThatTakesRoom", event -> handleTheEventWithAVeryLongMethodName(event),
        "b", e -> e);
    texts(
        "a", """
            one
            """,
        "b", """
            two
            """);
    blank(
        "a",

            event -> {
              run();
            },
        "b", e -> {});
    three(
        "start", 1, event -> {
          log(event);
        },
        "stop", 2, event -> stop(event),
        event -> {
          run(event);
        });
  }
}"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void f() {
        first(
          () -> {
            run();
          }, "a",
          () -> {
            stop();
          }, "b"
        );
        anonymous(
          "a", new Runnable() {
            public void run() {}
          },
          "b", new Runnable() {
            public void run() {}
          }
        );
        signatures(
          "aVeryLongKeyNameThatTakesRoomAndMore",
            (VeryLongParameterTypeName event) -> {
              log(event);
            },
          "b", e -> {}
        );
        arrays(
          "aVeryLongKeyName",
            new int[] {1, 2, 3, 4, 5, 6, 7, 8, 9},
          "regions", new String[] {
            "north",
            "south",
            "east",
            "west",
            "central",
          },
          "b", new int[] {1}
        );
        bodies(
          "aVeryLongKeyNameThatTakesRoom", event ->
            handleTheEventWithAVeryLongMethodName(
              event
            ),
          "b", e -> e
        );
        texts(
          "a", """
            one
            """,
          "b", """
            two
            """
        );
        blank(
          "a",

            event -> {
              run();
            },
          "b", e -> {}
        );
        three(
          "start", 1, event -> {
            log(event);
          },
          "stop", 2, event -> stop(event),
          event -> {
            run(event);
          }
        );
      }
    }
    "#);
}

#[test]
fn argument_rows_keep_their_rows_in_every_argument_list() {
    let source = r#"enum Color {
  RED(
      "red", 1,
      "rouge", 2);
  Color(Object... values) {}
}
class C {
  C() {
    this(
        "a", 1,
        "b", 2);
  }
  C(Object... values) {
    Object o = new Foo(
        "a", 1,
        "b", 2) {
      void g() {}
    };
    Map<String, Integer> m = ImmutableMap.builder().putAll(
        "alpha", 1,
        "beta", 2).build();
  }
}"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    enum Color {
      RED(
        "red", 1,
        "rouge", 2
      );

      Color(Object... values) {}
    }

    class C {
      C() {
        this(
          "a", 1,
          "b", 2
        );
      }

      C(Object... values) {
        Object o = new Foo(
          "a", 1,
          "b", 2
        ) {
          void g() {}
        };
        Map<String, Integer> m =
          ImmutableMap.builder()
            .putAll(
              "alpha", 1,
              "beta", 2
            )
            .build();
      }
    }
    "#);
}

#[test]
fn comments_in_argument_rows_keep_their_places() {
    // A comment after a grouped argument's row stays after its comma, and one
    // that puts a lambda's body below its `->` leaves the row's other lines as
    // they are without it.
    let source = r#"class C {
  void f() {
    comments( // open
        // first row
        "a", 1, // after a
        "b", 2,
        // before c
        "c", 3 /* last */);
    handlers = Map.of(
        // start handler
        "start", event -> {
          log(event);
        }, // after start
        "stop", event -> {
          stop(event);
        } /* after stop */,
        "end", event -> end(event)
        // after end
        );
    below = Map.of(
        "start", event ->
            // why
            startTheEventWithALongName(event),
        "stop", event -> stop(event));
    without = Map.of(
        "start", event ->
            startTheEventWithALongName(event),
        "stop", event -> stop(event));
    lastRow = Map.of(
        "start", event -> start(event),
        "stop", event ->
            // last
            stopTheEventWithALongName(event));
    chain = Map.of(
        "start", event -> context ->
            // chain
            startTheEvent(event, context),
        "stop", event -> stop(event));
  }
}"#;
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void f() {
        comments( // open
          // first row
          "a", 1, // after a
          "b", 2,
          // before c
          "c", 3 /* last */
        );
        handlers = Map.of(
          // start handler
          "start", event -> {
            log(event);
          }, // after start
          "stop", event -> {
            stop(event);
          } /* after stop */,
          "end", event -> end(event)
          // after end
        );
        below = Map.of(
          "start", event ->
            // why
            startTheEventWithALongName(event),
          "stop", event -> stop(event)
        );
        without = Map.of(
          "start", event ->
            startTheEventWithALongName(event),
          "stop", event -> stop(event)
        );
        lastRow = Map.of(
          "start", event -> start(event),
          "stop", event ->
            // last
            stopTheEventWithALongName(event)
        );
        chain = Map.of(
          "start", event -> context ->
            // chain
            startTheEvent(event, context),
          "stop", event -> stop(event)
        );
      }
    }
    "#);
}

#[test]
fn comments_after_an_argument_row_leave_its_lines_as_they_are() {
    // A row's grouped argument breaks the same without the comment, on either
    // side of the row's comma and before the list's `)`.
    let source = r#"class C {
  void f() {
    put(
        1, () -> { ping(); } // line
        ,
        2, () -> { ping(); }
        // own line
        ,
        3, () -> { ping(); } /* block */
        ,
        4, () -> { ping(); }, /* after the comma */
        5, () -> { ping(); } // last
        );
    kinds(
        1, new Runnable() { public void run() {} } // class
        ,
        2, (() -> { ping(); }) // parentheses
        ,
        3, (Runnable) () -> { ping(); } // cast
        ,
        4, (Runnable) () -> first.isOpenNowAndReadyForTheCustomer(ready) // expression
        ,
        5, new String[] {"north", "south", "east", "west", "central", "all"} // array
        );
  }
}"#;
    let options = Options { line_width: line_width(60), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void f() {
        put(
          1, () -> {
            ping();
          }, // line
          2, () -> {
            ping();
          },
          // own line
          3, () -> {
            ping();
          } /* block */,
          4, () -> {
            ping();
          } /* after the comma */,
          5, () -> {
            ping();
          } // last
        );
        kinds(
          1, new Runnable() {
            public void run() {}
          }, // class
          2, (() -> {
            ping();
          }), // parentheses
          3, (Runnable) () -> {
            ping();
          }, // cast
          4, (Runnable) () ->
            first.isOpenNowAndReadyForTheCustomer(ready), // expression
          5, new String[] {
            "north",
            "south",
            "east",
            "west",
            "central",
            "all",
          } // array
        );
      }
    }
    "#);
}

#[test]
fn long_creation_argument_lists_break_one_per_line() {
    let source = "class C { void f() { cache = new ReplacementCache(firstExtremelyLongArgumentName, \
                  secondExtremelyLongArgumentName, thirdExtremelyLongArgumentName); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        cache = new ReplacementCache(
          firstExtremelyLongArgumentName,
          secondExtremelyLongArgumentName,
          thirdExtremelyLongArgumentName
        );
      }
    }
    ");
}

#[test]
fn long_argument_lists_break_one_per_line() {
    let source = "class C { void f() { dispatcher.submit(firstExtremelyLongArgumentName, \
                  secondExtremelyLongArgumentName, thirdExtremelyLongArgumentName); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        dispatcher.submit(
          firstExtremelyLongArgumentName,
          secondExtremelyLongArgumentName,
          thirdExtremelyLongArgumentName
        );
      }
    }
    ");
}

#[test]
fn blank_lines_between_arguments_break_the_list() {
    let source = "class C { void f() { call(first,\n\nsecond, third); \
                  call(first // after\n\n, second, x -> { return x; }); \
                  call(first, // after\n\nsecond, third); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        call(
          first,

          second,
          third
        );
        call(
          first, // after
          second,
          x -> {
            return x;
          }
        );
        call(
          first, // after

          second,
          third
        );
      }
    }
    ");
}

#[test]
fn only_a_blank_line_after_the_comma_breaks_the_arguments() {
    let source = r#"class C { void f() {
List<String> regions = List.of(
  "north",
  "south"

  ,

  "east",
  "west"
);
List<String> zones = List.of(
  "inner"

  , "outer"
);
} }"#;
    assert_snapshot!(fmt(source), @r#"
    class C {
      void f() {
        List<String> regions = List.of(
          "north",
          "south",

          "east",
          "west"
        );
        List<String> zones = List.of("inner", "outer");
      }
    }
    "#);
}

#[test]
fn line_breaks_before_an_argument_comma_keep_the_list_together() {
    let source = "class C { void f() { call(first\n,\nsecond); \
                  call(first /* a */\n\n, second, x -> { return x; }); } \
                  @A(x = 1\n,\ny = 2) void g() {} }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        call(first, second);
        call(first /* a */, second, x -> {
          return x;
        });
      }

      @A(x = 1, y = 2)
      void g() {}
    }
    ");
}

#[test]
fn comments_between_arguments_keep_their_lines_around_a_blank_line() {
    let source = "class C { void f() { call(first,\n\n// leads second\nsecond); \
                  call(first,\n// leads second\n\nsecond); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        call(
          first,

          // leads second
          second
        );
        call(
          first,
          // leads second

          second
        );
      }
    }
    ");
}

#[test]
fn long_binary_chains_break_before_operators() {
    let source = "class C { boolean f() { return firstExtremelyLongConditionFlag && \
                  secondExtremelyLongConditionFlag && thirdExtremelyLongConditionFlag; } }";
    assert_snapshot!(fmt(source), @"
    class C {
      boolean f() {
        return firstExtremelyLongConditionFlag
          && secondExtremelyLongConditionFlag
          && thirdExtremelyLongConditionFlag;
      }
    }
    ");
}

#[test]
fn short_member_chains_stay_flat() {
    let source = "class C { String f(User user) { return user.profile().displayName(); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      String f(User user) {
        return user.profile().displayName();
      }
    }
    ");
}

#[test]
fn long_member_chains_break_before_selectors() {
    let source = "class C { String f(Source source) { return source.firstExtremelyLongSelectorName()\
                  .secondExtremelyLongSelectorName().thirdExtremelyLongSelectorName(); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      String f(Source source) {
        return source
          .firstExtremelyLongSelectorName()
          .secondExtremelyLongSelectorName()
          .thirdExtremelyLongSelectorName();
      }
    }
    ");
}

#[test]
fn member_accesses_before_the_first_call_stay_with_the_head() {
    let source = "class C { void f() { this.aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbb\
                  .ccccccccccccccccc(argumentOne).dddddddddddddddd(argumentTwo)\
                  .eeeeeeeeeeeeeee(argumentThree); \
                  values[0].aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbb\
                  .ccccccccccccccccc(argumentOne).dddddddddddddddd(argumentTwo); \
                  value = this.aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\
                  .cccccccccccccccccc(argumentOne); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        this.aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbb
          .ccccccccccccccccc(argumentOne)
          .dddddddddddddddd(argumentTwo)
          .eeeeeeeeeeeeeee(argumentThree);
        values[0].aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbb
          .ccccccccccccccccc(argumentOne)
          .dddddddddddddddd(argumentTwo);
        value = this.aaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.cccccccccccccccccc(
          argumentOne
        );
      }
    }
    ");
}

#[test]
fn long_stream_chains_keep_entry_call_with_receiver() {
    let source = "class C { DriverPropertyInfo[] f(Properties properties) { return allProperties().stream()\
                  .filter(property -> property.isValid(properties))\
                  .map(property -> getDriverPropertyInfo(property, properties))\
                  .toArray(DriverPropertyInfo[]::new); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      DriverPropertyInfo[] f(Properties properties) {
        return allProperties().stream()
          .filter(property -> property.isValid(properties))
          .map(property -> getDriverPropertyInfo(property, properties))
          .toArray(DriverPropertyInfo[]::new);
      }
    }
    ");
}

#[test]
fn a_broken_chains_first_line_runs_through_its_first_stream_call() {
    // The statements start at column 4, so the lines have the 50 columns the
    // rule's example gives them.
    let source = "class C { \
                  Object a() { return orders.stream().filter(order -> order.isOpen()).map(order -> order.customer()).toList(); } \
                  Object b() { return this.orders.values().stream().filter(order -> order.isOpen()).map(order -> order.customer()).toList(); } \
                  Object c() { return request.headers().firstValue(\"Authorization\").map(value -> value.trim()).orElseThrow(); } \
                  Object d() { return ordersByRegionAndShippingMethod.values().parallelStream().filter(order -> order.isOpen()).toList(); } \
                  Object e() { return orders.stream().collect(toSet()).stream().map(order -> order.customer()).toList(); } \
                  Object g() { return orders.stream().map(order -> order.customerWithLongName()); } \
                  Object h() { return orders.stream().toList(); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class C {
      Object a() {
        return orders.stream()
          .filter(order -> order.isOpen())
          .map(order -> order.customer())
          .toList();
      }

      Object b() {
        return this.orders.values().stream()
          .filter(order -> order.isOpen())
          .map(order -> order.customer())
          .toList();
      }

      Object c() {
        return request
          .headers()
          .firstValue("Authorization")
          .map(value -> value.trim())
          .orElseThrow();
      }

      Object d() {
        return ordersByRegionAndShippingMethod
          .values()
          .parallelStream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object e() {
        return orders.stream()
          .collect(toSet())
          .stream()
          .map(order -> order.customer())
          .toList();
      }

      Object g() {
        return orders.stream()
          .map(order -> order.customerWithLongName());
      }

      Object h() {
        return orders.stream().toList();
      }
    }
    "#);
}

#[test]
fn a_chain_of_two_calls_breaks_between_them_where_each_call_fits_on_one_line() {
    // The statements start at column 4, so the lines have the 50 columns the
    // rule's example gives them.
    let source = "class C { void f() { \
                  when(service.getAppointment(context.id())).thenReturn(Optional.of(existing)); \
                  Mockito.when(service.findOrder(order.id())).thenReturn(Optional.of(existing)); \
                  service.getAppointment(context.id()).thenReturn(Optional.of(existing)); \
                  verify(mailer).send(orderConfirmationFor(customer), addressOf(customer)); \
                  Appointment appointment = when(service.getAppointment(context.id())).thenReturn(Optional.of(existing)); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    // After the `=`, the chain's first line is its first operand, which
    // starts the next line rather than break on the line of the `=`.
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        when(service.getAppointment(context.id()))
          .thenReturn(Optional.of(existing));
        Mockito.when(service.findOrder(order.id()))
          .thenReturn(Optional.of(existing));
        service
          .getAppointment(context.id())
          .thenReturn(Optional.of(existing));
        verify(mailer).send(
          orderConfirmationFor(customer),
          addressOf(customer)
        );
        Appointment appointment =
          when(service.getAppointment(context.id()))
            .thenReturn(Optional.of(existing));
      }
    }
    ");
}

#[test]
fn a_chain_of_one_call_breaks_before_it_where_its_line_through_the_paren_does_not_fit() {
    // The statements start at column 4, so the lines have the 50 columns the
    // rule's example gives them.
    let source = "class C { void f() { \
                  log(orderShippedText.formatted(order.id(), customer.name())); \
                  log(\"Order %s shipped to %s\".formatted(order.id(), customer.name())); \
                  log(orderShippedToCustomerTemplateTextWithDate.formatted(order.id(), customer.name(), date)); \
                  log(\"Order %s was shipped to the customer %s on %s\".formatted(order.id(), customer.name(), date)); \
                  log(orderShippedToCustomerTemplateTextWithDate.strip()); \
                  log(this.orderShippedToCustomerTemplateText.formatted(order.id())); \
                  log(order.shippedToCustomerTemplateTextWithDate.strip()); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class C {
      void f() {
        log(orderShippedText.formatted(
          order.id(),
          customer.name()
        ));
        log("Order %s shipped to %s".formatted(
          order.id(),
          customer.name()
        ));
        log(
          orderShippedToCustomerTemplateTextWithDate
            .formatted(order.id(), customer.name(), date)
        );
        log(
          "Order %s was shipped to the customer %s on %s"
            .formatted(order.id(), customer.name(), date)
        );
        log(
          orderShippedToCustomerTemplateTextWithDate
            .strip()
        );
        log(
          this.orderShippedToCustomerTemplateText
            .formatted(order.id())
        );
        log(
          order.shippedToCustomerTemplateTextWithDate
            .strip()
        );
      }
    }
    "#);
}

#[test]
fn a_chain_of_one_call_breaks_before_it_after_a_capitalized_name_or_this() {
    let source = "class C { void f() { \
                  log(OrderShippedToCustomerTemplateTextWithDateX.formatted(order.id(), customer.name())); \
                  log(this.formatOrderShippedToCustomerTemplateTextNow(order.id(), customer.name())); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        log(
          OrderShippedToCustomerTemplateTextWithDateX
            .formatted(order.id(), customer.name())
        );
        log(
          this
            .formatOrderShippedToCustomerTemplateTextNow(
              order.id(),
              customer.name()
            )
        );
      }
    }
    ");
}

#[test]
fn a_chain_of_one_call_on_its_own_line_lines_up_with_the_operators_after_it() {
    let source = "class C { void f() { \
                  log(orderShippedToCustomerTemplateTextWithDate.matches(order.id()) ? first : second); \
                  log(\"Order %s was shipped to the customer %s on %s\".formatted(order.id(), date) \
                  + suffix + more); \
                  log(!orderShippedToCustomerTemplateTextWithDateXXX.matches(a) && second.isDone(b, c, d)); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class C {
      void f() {
        log(
          orderShippedToCustomerTemplateTextWithDate
            .matches(order.id())
            ? first
            : second
        );
        log(
          "Order %s was shipped to the customer %s on %s"
            .formatted(order.id(), date)
            + suffix
            + more
        );
        log(
          !orderShippedToCustomerTemplateTextWithDateXXX
            .matches(a)
            && second.isDone(b, c, d)
        );
      }
    }
    "#);
}

#[test]
fn a_chain_of_two_calls_breaks_before_a_call_whose_lambda_fits_on_its_line() {
    let source = "class C { void f() { \
                  when(service.getAppointment(context.id())).thenAnswer(i -> result(i)); \
                  Stream<Value> values = Stream.of(firstValue, secondValue).filter(value -> value.isPresentAndValid()); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        when(service.getAppointment(context.id()))
          .thenAnswer(i -> result(i));
        Stream<Value> values =
          Stream.of(firstValue, secondValue)
            .filter(value -> value.isPresentAndValid());
      }
    }
    ");
}

#[test]
fn a_line_comment_after_a_first_operand_leaves_it_on_one_line() {
    let source = "class A { void m() {
      boolean ready = isEligible(order.customer(), order.region()) // c
        && isShippable(order);
      int count = isEligible(order.customer(), order.region()) // c
        ? isShippable(order) : other(order, region, 1);
      List<Order> open = Stream.of(firstOrder, secondOrder) // c
        .filter(order -> isShippable(order)).sorted(comparing(Order::date)).toList();
      orders.removeIf(order -> isEligible(order.customer(), order.region()) // c
        && isShippable(order));
      boolean late = orders.in(region).of(me).any(Order::late) // c
        && isShippable(order);
      boolean shippable = isEligible(order.customerWithAddress(), order.region()) // c
        && isShippable(order);
      boolean broken = isEligible(order.customer(), // c
        order.region()) && isShippable(order);
    } }";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        boolean ready =
          isEligible(order.customer(), order.region()) // c
          && isShippable(order);
        int count =
          isEligible(order.customer(), order.region()) // c
            ? isShippable(order)
            : other(order, region, 1);
        List<Order> open =
          Stream.of(firstOrder, secondOrder) // c
            .filter(order -> isShippable(order))
            .sorted(comparing(Order::date))
            .toList();
        orders.removeIf(order ->
          isEligible(order.customer(), order.region()) // c
          && isShippable(order)
        );
        boolean late =
          orders.in(region).of(me).any(Order::late) // c
          && isShippable(order);
        boolean shippable = isEligible(
          order.customerWithAddress(),
          order.region()
        ) // c
          && isShippable(order);
        boolean broken = isEligible(
          order.customer(), // c
          order.region()
        ) && isShippable(order);
      }
    }
    ");
}

#[test]
fn a_line_comment_between_the_arguments_of_a_chains_last_call_leaves_its_breaks() {
    let source = "class A { void m() {
      order.customer.addresses().replaceShipping(findAddress(order, region), // c
        order.customer.defaults().shippingAddress());
      order.customer.addresses().replaceShipping( // c
        findAddress(order, region), order.customer.defaults().shippingAddress());
      order.customer.addresses().replace(first, // c
        second);
      if (order.customer.addresses().has(first, // c
        second)) { ship(order); }
      order.customer.addresses().update(first, // c
        second, address -> { ship(order, address); });
      order.customer.addresses().replaceShipping(first, // c
        switch (region) { case EU -> second; default -> third; });
    } }";
    let options =
        Options { line_width: line_width(60), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        order.customer
          .addresses()
          .replaceShipping(
            findAddress(order, region), // c
            order.customer.defaults().shippingAddress()
          );
        order.customer
          .addresses()
          .replaceShipping( // c
            findAddress(order, region),
            order.customer.defaults().shippingAddress()
          );
        order.customer.addresses().replace(
          first, // c
          second
        );
        if (order.customer.addresses().has(
          first, // c
          second
        )) {
          ship(order);
        }
        order.customer.addresses().update(
          first, // c
          second,
          address -> {
            ship(order, address);
          }
        );
        order.customer.addresses().replaceShipping(
          first, // c
          switch (region) {
            case EU -> second;
            default -> third;
          }
        );
      }
    }
    ");
}

#[test]
fn only_a_comment_before_a_chains_stream_call_keeps_it_apart() {
    let source = "class C { \
                  Object a() { return orders // open\n.stream().filter(order -> order.isOpen()).toList(); } \
                  Object b() { return orders.stream() // open\n.filter(order -> order.isOpen()).toList(); } \
                  Object c() { return orders./* open */stream().filter(order -> order.isOpen()).toList(); } \
                  Object d() { return orders.stream().filter(order -> order.isOpen()) // open\n.toList(); } \
                  Object e() { return orders\n\n.stream().filter(order -> order.isOpen()).toList(); } \
                  Object g() { return orders /* open */ .stream().filter(order -> order.isOpen()).toList(); } \
                  Object h() { return orders.stream() /* open */ .filter(order -> order.isOpen()).toList(); } \
                  Object i() { return orders.stream()\n// open\n.filter(order -> order.isOpen()).toList(); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      Object a() {
        return orders // open
          .stream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object b() {
        return orders.stream() // open
          .filter(order -> order.isOpen())
          .toList();
      }

      Object c() {
        return orders
          /* open */ .stream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object d() {
        return orders.stream()
          .filter(order -> order.isOpen()) // open
          .toList();
      }

      Object e() {
        return orders

          .stream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object g() {
        return orders /* open */
          .stream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object h() {
        return orders.stream() /* open */
          .filter(order -> order.isOpen())
          .toList();
      }

      Object i() {
        return orders.stream()
          // open
          .filter(order -> order.isOpen())
          .toList();
      }
    }
    ");
}

#[test]
fn a_chain_whose_head_breaks_puts_its_stream_call_on_a_line_of_its_own() {
    let source = "class C { \
                  Object a() { return findOrders(customerIdentifier, regionIdentifier).stream().filter(order -> order.isOpen()).toList(); } \
                  Object b() { return load(key, k -> { return fetch(k); }).stream().filter(order -> order.isOpen()).toList(); } \
                  Object c() { return this // open\n.orders.stream().filter(order -> order.isOpen()).toList(); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      Object a() {
        return findOrders(
            customerIdentifier,
            regionIdentifier
          )
          .stream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object b() {
        return load(key, k -> {
            return fetch(k);
          })
          .stream()
          .filter(order -> order.isOpen())
          .toList();
      }

      Object c() {
        return this // open
          .orders
          .stream()
          .filter(order -> order.isOpen())
          .toList();
      }
    }
    ");
}

#[test]
fn a_call_head_on_one_line_keeps_its_stream_call() {
    let source = "class C { Object a() { \
                  return findOrders(customerIdentifier).stream().filter(order -> order.isOpen()).toList(); } }";
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      Object a() {
        return findOrders(customerIdentifier).stream()
          .filter(order -> order.isOpen())
          .toList();
      }
    }
    ");
}

#[test]
fn argument_bearing_chain_entry_breaks_before_selector() {
    let source = "class C { DateTimeFormatter f() { return new DateTimeFormatterBuilder()\
                  .append(ISO_LOCAL_DATE).appendLiteral(' ')\
                  .append(ISO_LOCAL_TIME).toFormatter(); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      DateTimeFormatter f() {
        return new DateTimeFormatterBuilder()
          .append(ISO_LOCAL_DATE)
          .appendLiteral(' ')
          .append(ISO_LOCAL_TIME)
          .toFormatter();
      }
    }
    ");
}

#[test]
fn long_conditionals_break_before_question_and_colon() {
    let source = "class C { String f() { return extremelyLongConditionExpressionFlag ? \
                  firstExtremelyLongResultValue : secondExtremelyLongResultValue; } }";
    assert_snapshot!(fmt(source), @"
    class C {
      String f() {
        return extremelyLongConditionExpressionFlag
          ? firstExtremelyLongResultValue
          : secondExtremelyLongResultValue;
      }
    }
    ");
}

#[test]
fn conditional_branches_align_past_their_operators_after_an_unindented_test() {
    let source = "class C { int f() { \
                  int h = firstExtremelyLongOperandName + secondExtremelyLongOperandName \
                  + thirdExtremelyLongOperandNameXX > 0 ? c : d; \
                  int i = c ? d : firstExtremelyLongOperandName + secondExtremelyLongOperandName \
                  + thirdExtremelyLongOperandNameXX > 0; \
                  call(firstExtremelyLongOperandName + secondExtremelyLongOperandName \
                  + thirdExtremelyLongOperandNameXX > 0 ? c : d); \
                  call((firstExtremelyLongOperandName > 0 || secondExtremelyLongOperandName > 0 \
                  || thirdOperandNameXXXX > 0) ? c : d); \
                  j = cond ? someObject.firstCall(argumentNumberOne, argumentNumberTwo, \
                  argumentNumberThreeXXXXXXXXXXXXXXX) : d; \
                  k = outerConditionName ? consequentName : nestedAlternateFirstOperandNameXXXXXXXXX \
                  + secondOperandNameXXXXXXXXXXXXX + thirdOperandNameXXXXXXXXXXXXXXXXXXXXX \
                  ? consequentOfNestedAlternate : alternateOfNestedAlternate; \
                  l = firstExtremelyLongConditionName ? secondConditionNameXXXXXXXXXXXXXXXX \
                  ? secondConsequentNameXXXXXXXXXXX : secondAlternateName : firstExtremelyLongAlternateName; \
                  m = (firstExtremelyLongOperandName > 0 || secondExtremelyLongOperandName > 0) \
                  ? firstConsequentName : secondAlternateName; \
                  n = (firstExtremelyLongOperandName > 0 && secondExtremelyLongOperandName > 0 \
                  && thirdExtremelyLongOperandNameXX > 0) ? c : d; \
                  o = (isBinary ? argType.erasure().isEquivalentTo(parameters[i].erasure()) \
                  : argType.isEquivalentTo(parameters[i])) ? ACCURATE_MATCH : IMPOSSIBLE_MATCH; \
                  return firstExtremelyLongOperandName + secondExtremelyLongOperandName \
                  + thirdExtremelyLongOperandNameXX > 0 ? c : d; } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      int f() {
        int h = firstExtremelyLongOperandName
              + secondExtremelyLongOperandName
              + thirdExtremelyLongOperandNameXX
            > 0
          ? c
          : d;
        int i = c
          ? d
          : firstExtremelyLongOperandName
              + secondExtremelyLongOperandName
              + thirdExtremelyLongOperandNameXX
            > 0;
        call(
          firstExtremelyLongOperandName
                + secondExtremelyLongOperandName
                + thirdExtremelyLongOperandNameXX
              > 0
            ? c
            : d
        );
        call(
          (
            firstExtremelyLongOperandName > 0
              || secondExtremelyLongOperandName > 0
              || thirdOperandNameXXXX > 0
          ) ? c : d
        );
        j = cond
          ? someObject.firstCall(
              argumentNumberOne,
              argumentNumberTwo,
              argumentNumberThreeXXXXXXXXXXXXXXX
            )
          : d;
        k = outerConditionName
          ? consequentName
          : nestedAlternateFirstOperandNameXXXXXXXXX
              + secondOperandNameXXXXXXXXXXXXX
              + thirdOperandNameXXXXXXXXXXXXXXXXXXXXX
            ? consequentOfNestedAlternate
            : alternateOfNestedAlternate;
        l = firstExtremelyLongConditionName
          ? secondConditionNameXXXXXXXXXXXXXXXX
            ? secondConsequentNameXXXXXXXXXXX
            : secondAlternateName
          : firstExtremelyLongAlternateName;
        m = (firstExtremelyLongOperandName > 0 || secondExtremelyLongOperandName > 0)
          ? firstConsequentName
          : secondAlternateName;
        n = (
          firstExtremelyLongOperandName > 0
            && secondExtremelyLongOperandName > 0
            && thirdExtremelyLongOperandNameXX > 0
        ) ? c : d;
        o = (
          isBinary
            ? argType.erasure().isEquivalentTo(parameters[i].erasure())
            : argType.isEquivalentTo(parameters[i])
        ) ? ACCURATE_MATCH : IMPOSSIBLE_MATCH;
        return firstExtremelyLongOperandName
              + secondExtremelyLongOperandName
              + thirdExtremelyLongOperandNameXX
            > 0
          ? c
          : d;
      }
    }
    ");
    let options = Options { indent_width: indent_width(4), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
        int f() {
            int h = firstExtremelyLongOperandName
                        + secondExtremelyLongOperandName
                        + thirdExtremelyLongOperandNameXX
                    > 0
                ? c
                : d;
            int i = c
                ? d
                : firstExtremelyLongOperandName
                      + secondExtremelyLongOperandName
                      + thirdExtremelyLongOperandNameXX
                  > 0;
            call(
                firstExtremelyLongOperandName
                            + secondExtremelyLongOperandName
                            + thirdExtremelyLongOperandNameXX
                        > 0
                    ? c
                    : d
            );
            call(
                (
                    firstExtremelyLongOperandName > 0
                        || secondExtremelyLongOperandName > 0
                        || thirdOperandNameXXXX > 0
                ) ? c : d
            );
            j = cond
                ? someObject.firstCall(
                      argumentNumberOne,
                      argumentNumberTwo,
                      argumentNumberThreeXXXXXXXXXXXXXXX
                  )
                : d;
            k = outerConditionName
                ? consequentName
                : nestedAlternateFirstOperandNameXXXXXXXXX
                    + secondOperandNameXXXXXXXXXXXXX
                    + thirdOperandNameXXXXXXXXXXXXXXXXXXXXX
                  ? consequentOfNestedAlternate
                  : alternateOfNestedAlternate;
            l = firstExtremelyLongConditionName
                ? secondConditionNameXXXXXXXXXXXXXXXX
                    ? secondConsequentNameXXXXXXXXXXX
                    : secondAlternateName
                : firstExtremelyLongAlternateName;
            m = (firstExtremelyLongOperandName > 0 || secondExtremelyLongOperandName > 0)
                ? firstConsequentName
                : secondAlternateName;
            n = (
                firstExtremelyLongOperandName > 0
                    && secondExtremelyLongOperandName > 0
                    && thirdExtremelyLongOperandNameXX > 0
            ) ? c : d;
            o = (
                isBinary
                    ? argType.erasure().isEquivalentTo(parameters[i].erasure())
                    : argType.isEquivalentTo(parameters[i])
            ) ? ACCURATE_MATCH : IMPOSSIBLE_MATCH;
            return firstExtremelyLongOperandName
                        + secondExtremelyLongOperandName
                        + thirdExtremelyLongOperandNameXX
                    > 0
                ? c
                : d;
        }
    }
    ");
}

#[test]
fn long_parameter_lists_break_one_per_line() {
    let source = "class C { void configure(ExtremelyLongBuilderTypeName firstParameter, \
                  AnotherExtremelyLongTypeName secondParameter) {} }";
    assert_snapshot!(fmt(source), @"
    class C {
      void configure(
        ExtremelyLongBuilderTypeName firstParameter,
        AnotherExtremelyLongTypeName secondParameter
      ) {}
    }
    ");
}

#[test]
fn declarator_lists_break_one_per_line() {
    // Outside a `for` header, a list with an initializer breaks even when it fits.
    let source = "class C { int firstVariable = 1, secondVariable = 2, thirdVariable = 3, \
                  fourthVariable = 4, fifthVariable = 5; int firstExtremelyLongFieldName, \
                  secondExtremelyLongFieldName, thirdExtremelyLongFieldName, fourth; int x, y; \
                  void f() { int a = 1, b = 2; int c, d = 3; \
                  for (int i = 0, n = size; i < n; i++) {} } }";
    assert_snapshot!(fmt(source), @"
    class C {
      int firstVariable = 1,
        secondVariable = 2,
        thirdVariable = 3,
        fourthVariable = 4,
        fifthVariable = 5;
      int firstExtremelyLongFieldName,
        secondExtremelyLongFieldName,
        thirdExtremelyLongFieldName,
        fourth;
      int x, y;

      void f() {
        int a = 1,
          b = 2;
        int c,
          d = 3;
        for (int i = 0, n = size; i < n; i++) {}
      }
    }
    ");
}

#[test]
fn declarators_break_from_their_type_only_when_they_do_not_fit() {
    let source = "class A { LongTypeName longVariableName; int[] longVariableNames[]; \
                  Map<String, Long> namesToCounts = counts(); int fits = 1; \
                  void f() { LongTypeName longVariableName = 1, other = 2; \
                  for (LongTypeName longVariableName = first(); ; ) {} } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      LongTypeName
        longVariableName;
      int[] longVariableNames[];
      Map<String, Long>
        namesToCounts = counts();
      int fits = 1;

      void f() {
        LongTypeName
          longVariableName = 1,
          other = 2;
        for (
          LongTypeName
            longVariableName =
              first();
          ;
        ) {}
      }
    }
    ");
}

#[test]
fn a_lone_simple_type_argument_splits_only_when_no_other_break_fits() {
    let source = "class A { public static final List<ColumnMetadata> TPCH_NATION_SCHEMA_WITH_A_LONG_NAME = ImmutableList.<ColumnMetadata>builder().add(first).add(second).build(); } \
                  class A { public static final List<ColumnMetadata> TPCH_NATION_SCHEMA_WITH_A_LONG_NAME = ImmutableList.<ColumnMetadata>builder().add(firstColumnWithAVeryLongNameForTheNationSchema).add(secondColumnWithAVeryLongNameForTheNationSchema).build(); } \
                  class A { <FirstTypeParameterNameThatIsVeryVeryVeryLong extends Comparable<FirstTypeParameterNameThatIsVeryVeryVeryLong>, SecondTypeParameterNameThatIsAlsoQuiteLongToForceIt> void f() { run(); } } \
                  class B { private static final Optional<ReplicatedOrderRepositoryWithRetryingConnectionPoolAndCachedQueryResultsProviders> cachedOrderRepositoryInstance = null; }";
    assert_snapshot!(format_stable(source), @"
    class A {
      public static final List<ColumnMetadata> TPCH_NATION_SCHEMA_WITH_A_LONG_NAME =
        ImmutableList.<ColumnMetadata>builder().add(first).add(second).build();
    }

    class A {
      public static final List<ColumnMetadata> TPCH_NATION_SCHEMA_WITH_A_LONG_NAME =
        ImmutableList.<ColumnMetadata>builder()
          .add(firstColumnWithAVeryLongNameForTheNationSchema)
          .add(secondColumnWithAVeryLongNameForTheNationSchema)
          .build();
    }

    class A {
      <
        FirstTypeParameterNameThatIsVeryVeryVeryLong
          extends Comparable<FirstTypeParameterNameThatIsVeryVeryVeryLong>,
        SecondTypeParameterNameThatIsAlsoQuiteLongToForceIt
      > void f() {
        run();
      }
    }

    class B {
      private static final Optional<
        ReplicatedOrderRepositoryWithRetryingConnectionPoolAndCachedQueryResultsProviders
      > cachedOrderRepositoryInstance = null;
    }
    ");
}

/// The break after a cast's `)` and the break before a qualified name's `.`
/// come before a lone simple type argument splits.
#[test]
fn a_lone_simple_type_argument_splits_after_a_cast_or_a_qualified_name_breaks() {
    let source = "class Example { java.util.concurrent.atomic.AtomicReference<OrderLine> reference; \
        void run() { Object lines = (Comparable<Object>) Collections.<OrderLine>emptyList(); } }";
    let options =
        Options { line_width: line_width(54), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class Example {
      java.util.concurrent.atomic
        .AtomicReference<OrderLine> reference;

      void run() {
        Object lines =
          (Comparable<Object>)
            Collections.<OrderLine>emptyList();
      }
    }
    ");
}

#[test]
fn comments_before_a_declarator_that_breaks_from_its_type() {
    let source = "class A { LongTypeName /* c */ longVariableName; \
                  LongTypeName // a comment wider than the line\n longVariableName; \
                  LongTypeName /* c */\n longVariableName; \
                  LongTypeName /* a comment wider than the line */\n longVariableName; \
                  LongTypeName\n// own line\nlongVariableName; \
                  LongTypeName\n/* own line */\nlongVariableName; }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      LongTypeName
        /* c */ longVariableName;
      LongTypeName // a comment wider than the line
        longVariableName;
      LongTypeName /* c */
        longVariableName;
      LongTypeName
        /* a comment wider than the line */ longVariableName;
      LongTypeName
        // own line
        longVariableName;
      LongTypeName
        /* own line */
        longVariableName;
    }
    ");
}

/// Comments ending the type's line with a block comment move past the break
/// before the name when that line does not fit.
#[test]
fn block_comments_ending_a_type_line_move_past_the_break_before_the_name() {
    let source = "class A { void f(LongTypeName /* a comment */\n longVariableName) { \
                  for (LongTypeName /* a comment */\n longVariableName : values) {} \
                  try {} catch (LongTypeName /* a comment */\n longVariableName) {} \
                  LongTypeName /* a comment */\n first, second; } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void f(
        LongTypeName
          /* a comment */ longVariableName
      ) {
        for (LongTypeName
            /* a comment */ longVariableName :
            values) {}
        try {} catch (LongTypeName
            /* a comment */ longVariableName) {}
        LongTypeName
          /* a comment */ first,
          second;
      }
    }
    ");
}

/// A line comment ending the type's line does not count toward its width.
#[test]
fn a_line_comment_ending_a_type_line_keeps_a_fitting_type_whole() {
    let source = "class A { Map<String, List<Order>> // by name\n orders = load(); \
                  Map<String, List<Order>> // by name\n load() {} \
                  void f(Map<String, List<Order>> // by name\n orders) { \
                  for (Map<String, Order> // by name\n orders : all) {} \
                  Map<String, List<Order>> // by name\n first, second; } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      Map<String, List<Order>> // by name
        orders = load();

      Map<String, List<Order>> // by name
          load() {}

      void f(
        Map<String, List<Order>> // by name
          orders
      ) {
        for (Map<String, Order> // by name
            orders : all) {}
        Map<String, List<Order>> // by name
          first,
          second;
      }
    }
    ");
}

/// A blank line after a line comment ending the type's line goes, as one before
/// the name does. One between the comments leading the name stays.
#[test]
fn a_line_comment_ending_a_type_line_drops_the_blank_line_after_it() {
    let source = "class A { Order // placed\n\n // by hand\n\n // or online\n order; \
                  Order // placed\n\n last() {} }";
    assert_snapshot!(format_stable(source), @"
    class A {
      Order // placed
        // by hand

        // or online
        order;

      Order // placed
          last() {}
    }
    ");
}

#[test]
fn names_break_from_their_type_only_when_they_do_not_fit() {
    let source = "class A { void f(LongTypeName longVariableName, int fits) { \
                  try (LongTypeName longVariableName = open()) {} \
                  for (LongTypeName longVariableName : values) {} for (int fits : values) {} \
                  try {} catch (LongTypeName longVariableName) {} \
                  Runnable r = (LongTypeName longVariableName) -> {}; } \
                  void g(LongTypeNameOfTheClass this) {} \
                  void h(LongTypeName.Inner Outer.this) {} \
                  record R(LongTypeName longVariableName) {} }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void f(
        LongTypeName
          longVariableName,
        int fits
      ) {
        try (
          LongTypeName
            longVariableName =
              open()
        ) {}
        for (LongTypeName
            longVariableName :
            values) {}
        for (int fits : values) {}
        try {} catch (LongTypeName
            longVariableName) {}
        Runnable r = (
          LongTypeName
            longVariableName
        ) -> {};
      }

      void g(
        LongTypeNameOfTheClass
          this
      ) {}

      void h(
        LongTypeName.Inner
          Outer.this
      ) {}

      record R(
        LongTypeName
          longVariableName
      ) {}
    }
    ");
}

#[test]
fn comments_before_a_name_keep_their_lines_when_it_breaks_from_its_type() {
    let source = "class A { void f(LongTypeName /* c */ longVariableName, \
                  LongTypeName // a comment wider than the line\n longVariableName) { \
                  try (LongTypeName /* c */ longVariableName = open()) {} \
                  for (LongTypeName // line\n longVariableName : values) {} \
                  try {} catch (LongTypeName\n// own line\nlongVariableName) {} \
                  Runnable r = (LongTypeName /* c */ longVariableName) -> {}; } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void f(
        LongTypeName
          /* c */ longVariableName,
        LongTypeName // a comment wider than the line
          longVariableName
      ) {
        try (
          LongTypeName
            /* c */ longVariableName =
              open()
        ) {}
        for (LongTypeName // line
            longVariableName :
            values) {}
        try {} catch (LongTypeName
            // own line
            longVariableName) {}
        Runnable r = (
          LongTypeName
            /* c */ longVariableName
        ) -> {};
      }
    }
    ");
}

#[test]
fn method_and_element_names_break_from_their_type_only_when_they_do_not_fit() {
    // A moved method or element name indents twice, so it does not line up with
    // the body.
    let source = "class A { LongReturnTypeName longMethodNameHere() {} int fits() {} \
                  <T> LongTypeName<T> longMethodName(T value) throws Failure { return null; } \
                  abstract LongTypeName longMethodName(int first, int second); \
                  @interface B { LongTypeName longElementName() default x; \
                  LongTypeName longElementName() default {first, second}; } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      LongReturnTypeName
          longMethodNameHere() {}

      int fits() {}

      <T>
          LongTypeName<T>
              longMethodName(
                T value
              ) throws Failure {
        return null;
      }

      abstract LongTypeName
          longMethodName(
            int first,
            int second
          );

      @interface B {
        LongTypeName
            longElementName()
                default x;

        LongTypeName
            longElementName()
                default {
                  first,
                  second,
                };
      }
    }
    ");
}

#[test]
fn comments_before_a_method_or_element_name_keep_their_lines() {
    let source = "class A { LongTypeName /* c */ longMethodName() {} \
                  LongTypeName // a comment wider than the line\n longMethodName() {} \
                  LongTypeName\n// own line\nlongMethodName() {} \
                  int /* c */ f(int first, int second) {} \
                  @interface B { LongTypeName /* c */ longElementName(); \
                  LongTypeName // line\n longElementName() default x; } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      LongTypeName
          /* c */ longMethodName() {}

      LongTypeName // a comment wider than the line
          longMethodName() {}

      LongTypeName
          // own line
          longMethodName() {}

      int /* c */ f(
        int first,
        int second
      ) {}

      @interface B {
        LongTypeName
            /* c */ longElementName();

        LongTypeName // line
            longElementName()
                default x;
      }
    }
    ");
}

#[test]
fn signature_tail_counts_toward_the_line_width() {
    // The parameters alone fit, but ` throws … {` pushes the line past the
    // width — the signature must still break somewhere. The default clause
    // layout takes the `throws` break, which is the cheaper of the two; the
    // point here is that the tail is measured at all.
    let source = "class C { void write(String path, String data) throws \
                  java.io.IOException, java.lang.IllegalStateException {} }";
    assert_snapshot!(fmt(source), @"
    class C {
      void write(String path, String data)
          throws java.io.IOException, java.lang.IllegalStateException {}
    }
    ");
}

/// A comment between the modifiers and a method's `<` ends at that token, so
/// breaking the type parameters after it does not move the comment onto its
/// own line on the next pass.
#[test]
fn modifier_comment_stays_before_broken_method_type_parameters() {
    let source = "class C { static /* method type parameters */ <U /* method bound */ extends Number> \
                  U identity(U value) { return value; } }";
    let options = Options { line_width: line_width(60), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      static /* method type parameters */ <
        U /* method bound */ extends Number
      > U identity(U value) {
        return value;
      }
    }
    ");
}

#[test]
fn unicode_literal_width_breaks_argument_lists_by_display_column() {
    let source = "class C { void f() { call(\"界界界界界界\", value); } }";
    let options = Options { line_width: line_width(30), ..Options::default() };

    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void f() {
        call(
          "界界界界界界",
          value
        );
      }
    }
    "#);
}

#[test]
#[expect(clippy::unicode_not_nfc, reason = "the regression requires decomposed combining marks")]
fn combining_comment_width_keeps_fitting_argument_list_flat() {
    let source =
        "class C { void f() { call(first, /* e\u{301}e\u{301}e\u{301}e\u{301} */ second); } }";
    let options = Options { line_width: line_width(40), ..Options::default() };

    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        call(first, /* éééé */ second);
      }
    }
    ");
}

#[test]
fn retained_comment_tab_uses_column_aware_indent_width_stops() {
    let source = "class C { void f() { call(a, /* xy\ty */ b); } }";
    let options =
        Options { line_width: line_width(36), indent_width: indent_width(4), ..Options::default() };

    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
        void f() {
            call(a, /* xy	y */ b);
        }
    }
    ");
}

#[test]
fn empty_class_collapses() {
    assert_snapshot!(fmt("class  A { }\n"), @"class A {}");
}

#[test]
fn switch_arrow_bodies_break_at_narrow_widths() {
    let source = "class C { int f(int value) { return switch (value) { \
                  case FIRST_CONSTANT -> firstExtremelyLongResultValue; \
                  case SECOND -> calculate(firstArgument, secondArgument); \
                  default -> throw new IllegalStateException(); }; } }";
    let options = Options { line_width: line_width(46), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      int f(int value) {
        return switch (value) {
          case FIRST_CONSTANT ->
            firstExtremelyLongResultValue;
          case SECOND -> calculate(
            firstArgument,
            secondArgument
          );
          default ->
            throw new IllegalStateException();
        };
      }
    }
    ");
}

#[test]
fn switch_pattern_lists_wrap_and_keep_block_bodies_attached() {
    let source = "class C { void f(Object value) { switch (value) { \
                  case FirstExtremelyLongType _, SecondExtremelyLongType _ -> {} \
                  default -> {} } } }";
    let options = Options { line_width: line_width(58), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f(Object value) {
        switch (value) {
          case FirstExtremelyLongType _,
              SecondExtremelyLongType _ -> {}
          default -> {}
        }
      }
    }
    ");
}

#[test]
fn switch_arrow_breaks_preserve_comment_boundaries() {
    let source = "class C { int f(int value) { return switch (value) { \
                  case FIRST -> /* value */ firstExtremelyLongResultValue; \
                  case SECOND -> // failure\nthrow new IllegalStateException(); \
                  default -> /* fallback */ { yield 0; } }; } }";
    let options = Options { line_width: line_width(56), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      int f(int value) {
        return switch (value) {
          case FIRST ->
            /* value */ firstExtremelyLongResultValue;
          case SECOND -> // failure
            throw new IllegalStateException();
          default -> /* fallback */ {
            yield 0;
          }
        };
      }
    }
    ");
}

#[test]
fn text_blocks_and_switch_rule_bodies_indent_from_the_statement_after_a_multiline_comment() {
    let source = r#"class A {
  String s = """
            Tea\u000a            Green
            """.formatted("""
  Paid
  """);
  void f() {
    /* a
                b */ x = """
  hello
  """;
    /* a
b */ /* c
      * d */ x = 1;
    switch (a) {
      /* a
                b */ case FOO ->
  formatLabelOf(orderNum, customer, abcdef, abcdef);
    }
  }
}"#;
    let options = Options { line_width: line_width(54), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class A {
      String s = """
                Tea\u000a            Green
                """.formatted("""
        Paid
        """);

      void f() {
        /* a
                    b */ x = """
          hello
          """;
        /* a
    b */ /* c
          * d */ x = 1;
        switch (a) {
          /* a
                    b */ case FOO -> formatLabelOf(
            orderNum,
            customer,
            abcdef,
            abcdef
          );
        }
      }
    }
    "#);
    let options = Options { indent_style: IndentStyle::Tab, ..options };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class A {
    	String s = """
                Tea\u000a            Green
                """.formatted("""
    		Paid
    		""");

    	void f() {
    		/* a
                    b */ x = """
    			hello
    			""";
    		/* a
    b */ /* c
          * d */ x = 1;
    		switch (a) {
    			/* a
                    b */ case FOO -> formatLabelOf(
    				orderNum,
    				customer,
    				abcdef,
    				abcdef
    			);
    		}
    	}
    }
    "#);
}

#[test]
fn literal_headed_chain_keeps_its_only_call_where_its_line_through_the_paren_fits() {
    let source = "class C { String f(String fieldName) { return \
                  \"ARRAY type should be denoted by 'element' in the path; found '%s'\"\
                  .formatted(fieldName); } }";
    let options = Options { line_width: line_width(96), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      String f(String fieldName) {
        return "ARRAY type should be denoted by 'element' in the path; found '%s'".formatted(
          fieldName
        );
      }
    }
    "#);
}

#[test]
fn receiver_headed_chain_keeps_its_only_selector() {
    let source = "class C { void f(Dispatcher dispatcher) { dispatcher.submit(\
                  firstExtremelyLongArgumentName, secondExtremelyLongArgumentName, thirdArgument); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f(Dispatcher dispatcher) {
        dispatcher.submit(
          firstExtremelyLongArgumentName,
          secondExtremelyLongArgumentName,
          thirdArgument
        );
      }
    }
    ");
}

#[test]
fn lambda_expression_body_takes_the_arrow_break_only_when_it_has_to() {
    let source = "class C { void f() { first = value -> value.name(); \
                  second = value -> value.qualifiedName(); \
                  third = value -> value.qualifiedNameOfIt(); } }";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        first = value -> value.name();
        second =
          value -> value.qualifiedName();
        third = value ->
          value.qualifiedNameOfIt();
      }
    }
    ");
}

#[test]
fn lambda_block_body_keeps_hugging_the_arrow() {
    let source = "class C { void f() { register(registeredValue -> { counter++; }); } }";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        register(registeredValue -> {
          counter++;
        });
      }
    }
    ");
}

#[test]
fn lambda_array_creation_body_hugs_the_arrow() {
    let source = "class C { void f() { names.map(name -> new String[] {name.first(), \
                  name.middle(), name.last(), name.suffix(), name.title()}); \
                  supplier = () -> new int[] {100000, 200000, 300000, 400000, 500000, \
                  600000, 700000, 800000, 900000}; } }";
    let options = Options { line_width: line_width(84), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        names.map(
          name -> new String[] {
            name.first(),
            name.middle(),
            name.last(),
            name.suffix(),
            name.title(),
          }
        );
        supplier = () -> new int[] {
          100000, 200000, 300000, 400000, 500000, 600000, 700000, 800000, 900000,
        };
      }
    }
    ");
}

#[test]
fn curried_lambdas_break_after_their_arrows_as_a_chain() {
    let source = "class C { void f() { \
                  register(first -> second -> combineTheTwoValuesIntoOne(first, second, defaultThirdValueForAll)); \
                  register(first -> second -> { combine(first, second); }); \
                  register((String... first) -> second -> combine(first, second)); \
                  register((String... first) -> second -> combineTheTwoValuesIntoOne(first, second, defaultThird)); \
                  curried = first -> second -> third -> combineTheTwoValuesIntoOne(first, second, third, fourth); \
                  handler = firstParameterName -> secondParameterName -> thirdParameterName -> fourthParameterName -> fifth; \
                  a = b = c = first -> second -> combineTheTwoValuesIntoOne(first, second, thirdValueOfChain); } }";
    let options = Options { line_width: line_width(84), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        register(first -> second -> combineTheTwoValuesIntoOne(
          first,
          second,
          defaultThirdValueForAll
        ));
        register(first -> second -> {
          combine(first, second);
        });
        register((String... first) -> second -> combine(first, second));
        register((String... first) -> second ->
          combineTheTwoValuesIntoOne(first, second, defaultThird)
        );
        curried = first -> second -> third ->
          combineTheTwoValuesIntoOne(first, second, third, fourth);
        handler =
          firstParameterName ->
          secondParameterName ->
          thirdParameterName ->
          fourthParameterName ->
            fifth;
        a = b = c = first -> second ->
          combineTheTwoValuesIntoOne(first, second, thirdValueOfChain);
      }
    }
    ");
}

#[test]
fn own_line_comment_after_a_grouped_lambda_arrow_keeps_the_body_below() {
    let source = "class C { void f() { register(first -> // c\nsecond -> { combine(first, second); }); \
                  names.map(name -> // c\nnew String[] {name.first()}); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        register(first ->
          // c
          second -> {
            combine(first, second);
          }
        );
        names.map(name ->
          // c
          new String[] {name.first()}
        );
      }
    }
    ");
}

#[test]
fn line_comments_before_grouped_lambda_arrows_lead_the_body() {
    let source = "class C { void f() { \
                  handlers.put(key, first // end\n-> { combine(first); }); \
                  handlers.put(key, first -> second // end\n-> { combine(first, second); }); \
                  handlers.put(key, first -> second // middle\n-> third -> { combine(first, second, third); }); \
                  handlers.put(first // first\n-> { combine(first); }, key); \
                  handlers.put(key, first -> second /* inline */ -> { combine(first, second); }); } }";
    let options = Options { line_width: line_width(84), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        handlers.put(key, first -> { // end
          combine(first);
        });
        handlers.put(key, first -> second -> { // end
          combine(first, second);
        });
        handlers.put(key, first -> second ->
          // middle
          third -> {
            combine(first, second, third);
          }
        );
        handlers.put(first -> { // first
          combine(first);
        }, key);
        handlers.put(key, first -> second /* inline */ -> {
          combine(first, second);
        });
      }
    }
    ");
}

#[test]
fn grouped_arguments_break_inside_one_lambda_or_anonymous_class() {
    let source = r#"class C { void f() {
executor.submit(() -> { process(request); });
assertThrows(IllegalArgumentException.class, () -> { parser.parse(input); });
CompletableFuture.supplyAsync(() -> { Order order = load(id); return order.total(); }, executor);
button.addActionListener(new ActionListener() { @Override public void actionPerformed(ActionEvent event) { save(); } });
names.forEach(name -> System.out.println("Processing the incoming request with a fairly long message " + name));
assertEquals(expectedTotalForTheDiscountedOrder, calculator.totalFor(discountedOrderWithFreeShipping), () -> { String summary = describe(order); return "Unexpected total for " + summary; });
assertAll(() -> assertEquals(1, first), () -> assertEquals(2, second));
} }"#;
    let options = Options { indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void f() {
        executor.submit(() -> {
          process(request);
        });
        assertThrows(IllegalArgumentException.class, () -> {
          parser.parse(input);
        });
        CompletableFuture.supplyAsync(() -> {
          Order order = load(id);
          return order.total();
        }, executor);
        button.addActionListener(new ActionListener() {
          @Override public void actionPerformed(ActionEvent event) {
            save();
          }
        });
        names.forEach(name -> System.out.println(
          "Processing the incoming request with a fairly long message " + name
        ));
        assertEquals(
          expectedTotalForTheDiscountedOrder,
          calculator.totalFor(discountedOrderWithFreeShipping),
          () -> {
            String summary = describe(order);
            return "Unexpected total for " + summary;
          }
        );
        assertAll(
          () -> assertEquals(1, first),
          () -> assertEquals(2, second)
        );
      }
    }
    "#);
}

#[test]
fn grouped_first_argument_breaks_out_when_its_closing_line_does_not_fit() {
    let source = r#"class C { void f() {
foo(() -> { run(); }, argumentPastTheClosingLine);
foo(() -> { run(); }, executor);
foo(() -> { log("a message longer than the line"); }, executor);
foo(() -> { for (String name : names // note
) { run(); } }, executor);
if (foo(() -> { run(); // note
}, executor)) {}
foo(() -> { use("""
      text
      """); }, argumentPastTheClosingLine);
} }"#;
    let options = Options { line_width: line_width(30), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void f() {
        foo(
          () -> {
            run();
          },
          argumentPastTheClosingLine
        );
        foo(() -> {
          run();
        }, executor);
        foo(() -> {
          log(
            "a message longer than the line"
          );
        }, executor);
        foo(() -> {
          for (String name : names // note
          ) {
            run();
          }
        }, executor);
        if (foo(() -> {
          run(); // note
        }, executor)) {}
        foo(
          () -> {
            use("""
              text
              """);
          },
          argumentPastTheClosingLine
        );
      }
    }
    "#);
}

#[test]
fn a_first_lambda_is_grouped_only_before_a_small_argument() {
    let source = "class C { void f() {
run(() -> { process(order); }, executor);
run(() -> { process(order); }, index + 1);
run(() -> { process(order); }, pools.forRegion(region, zone));
run(() -> { process(order); }, pools.forRegion(order.region()));
run(() -> { process(order); }, a.b.c.d);
} }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        run(() -> {
          process(order);
        }, executor);
        run(() -> {
          process(order);
        }, index + 1);
        run(() -> {
          process(order);
        }, pools.forRegion(region, zone));
        run(
          () -> {
            process(order);
          },
          pools.forRegion(order.region())
        );
        run(
          () -> {
            process(order);
          },
          a.b.c.d
        );
      }
    }
    ");
}

#[test]
fn fully_broken_grouped_arguments_move_in_before_the_chain_calls() {
    let source = "class C { void f() { \
                  CompletableFuture.supplyAsync(() -> { return compute(); }, executor)\
                      .thenApply(value -> value + 1).join(); \
                  Tasks.supplyAsync(() -> { return compute(); }, executor)\
                      .thenApply(value -> value + 1).join(); \
                  assertThat(veryLongResult, reallyLongStatus)\
                      .defer(() -> { return compute(); }, executorWithLongerDescriptiveName)\
                      .finish().clear(); \
                  CompletableFuture.supplyAsync(() -> { return compute(); }, executor) // keep\n\
                      .thenApply(value -> value + 1).join(); } }";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        CompletableFuture.supplyAsync(
            () -> {
              return compute();
            },
            executor
          )
          .thenApply(value -> value + 1)
          .join();
        Tasks.supplyAsync(() -> {
          return compute();
        }, executor)
          .thenApply(value -> value + 1)
          .join();
        assertThat(
            veryLongResult,
            reallyLongStatus
          )
          .defer(
            () -> {
              return compute();
            },
            executorWithLongerDescriptiveName
          )
          .finish()
          .clear();
        CompletableFuture.supplyAsync(
            () -> {
              return compute();
            },
            executor
          ) // keep
          .thenApply(value -> value + 1)
          .join();
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn function_composition_arguments_break_even_when_they_fit() {
    let source = "class C { void f() { f(a(), g(() -> b())); compose(x -> x, y -> y); \
                  run(first, second); g(() -> b()); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        f(
          a(),
          g(() -> b())
        );
        compose(
          x -> x,
          y -> y
        );
        run(first, second);
        g(() -> b());
      }
    }
    ");
}

#[test]
fn array_creation_arguments_group_as_array_literals() {
    let source = r#"class C { void f() {
accept(key, new String[] {"first value", "second value", "third value", "fourth value"});
accept(key, new int[] {100000, 200000, 300000, 400000, 500000, 600000, 700000, 800000});
} }"#;
    assert_snapshot!(fmt_with_options(source, &Options { line_width: line_width(60), ..Options::default() }), @r#"
    class C {
      void f() {
        accept(key, new String[] {
          "first value",
          "second value",
          "third value",
          "fourth value",
        });
        accept(
          key,
          new int[] {
            100000, 200000, 300000, 400000, 500000, 600000,
            700000, 800000,
          }
        );
      }
    }
    "#);
}

#[test]
fn an_array_creation_argument_is_grouped_only_where_it_does_not_fit_on_a_line_of_its_own() {
    // The design's examples at a width of 50 past the method body's indent,
    // then an array creation under a cast, which reads as its operand.
    let options =
        Options { line_width: line_width(54), indent_width: indent_width(2), ..Options::default() };
    let examples = [r#"class A {
  void m() {
    recordTotals(
      new int[] {subtotal, shipping, taxes, fees}
    );
    assertTotals(
      "north",
      order,
      new int[] {subtotal, shipping, taxes, fees}
    );
    registerRegions(registry, new String[] {
      "north",
      "south",
      "east",
      "west",
      "central",
    });
    invoke(
      target,
      (Object) new String[] {"north", "south", "east"}
    );
  }
}
"#];
    assert_examples_print_as_shown(&examples, &options);
}

#[test]
fn cast_arguments_group_as_their_operand() {
    let source = "class C { void f() { executor.submit((Runnable) () -> { process(request); }); \
                  call((Runnable) () -> { a(); }, (Runnable) () -> { b(); }); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        executor.submit((Runnable) () -> {
          process(request);
        });
        call(
          (Runnable) () -> {
            a();
          },
          (Runnable) () -> {
            b();
          }
        );
      }
    }
    ");
}

#[test]
fn a_wrapped_lambda_argument_with_an_expression_body_is_placed_as_the_lambda_is() {
    // Under a cast, in parentheses, and in both.
    let source = "class C { void f() {
run((Runnable) () -> order.isOpenNow() && ready);
run((Runnable) () -> order.isOpenNowAndReadyForTheCustomer() && ready);
run((() -> order.isOpenNowAndReadyForTheCustomer() && ready));
run(((Runnable) (() -> order.isOpenNowAndReadyForTheCustomer() && ready)));
run((Runnable) () -> first.isOpenAndReady(secondArgument, thirdArgumentOfIt));
run((() -> first.isOpenAndReady(secondArgument, thirdArgumentOfIt, fourth)));
run(context, (Runnable) () -> first.isOpenAndReady(secondArgument, thirdArgumentOfIt));
run((Supplier<int[]>) () -> new int[] {firstValueOfIt, secondValueOfIt, third});
run((Merger<Order>) first -> second -> first.isOpenNowAndReady() && second.isReady());
run((Function<Order, Region>) (order, customer) -> order.isOpenNowAndReady());
run((Runnable) /* later */ () -> order.isOpenNowAndReadyForTheCustomer() && ready);
} }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        run((Runnable) () ->
          order.isOpenNow() && ready
        );
        run((Runnable) () ->
          order.isOpenNowAndReadyForTheCustomer()
          && ready
        );
        run((() ->
          order.isOpenNowAndReadyForTheCustomer()
          && ready
        ));
        run(((Runnable) (() ->
          order.isOpenNowAndReadyForTheCustomer()
          && ready
        )));
        run((Runnable) () -> first.isOpenAndReady(
          secondArgument,
          thirdArgumentOfIt
        ));
        run((() -> first.isOpenAndReady(
          secondArgument,
          thirdArgumentOfIt,
          fourth
        )));
        run(
          context,
          (Runnable) () -> first.isOpenAndReady(
            secondArgument,
            thirdArgumentOfIt
          )
        );
        run(
          (Supplier<int[]>) () -> new int[] {
            firstValueOfIt,
            secondValueOfIt,
            third,
          }
        );
        run((Merger<Order>) first -> second ->
          first.isOpenNowAndReady()
          && second.isReady()
        );
        run(
          (Function<Order, Region>) (
            order,
            customer
          ) -> order.isOpenNowAndReady()
        );
        run(
          (Runnable) /* later */ () ->
            order.isOpenNowAndReadyForTheCustomer()
            && ready
        );
      }
    }
    ");
}

#[test]
fn parenthesized_arguments_group_as_what_they_hold() {
    let source = r#"class C { void f() {
add((() -> { ping(); }), 500);
add(500, ((() -> { ping(); })));
run((Runnable) (() -> { ping(); }));
add((new Runnable() { public void run() { ping(); } }), 500);
accept(key, (new String[] {"north", "north-east", "east", "south-east", "south"}));
accept(key, (new int[] {11000, 12000, 13000, 14000, 15000, 16000, 17000, 18000}));
accept((new int[] {subtotal, shipping, taxes, fees, others}));
add((() -> { ping(); }), (ready ? 1 : 2));
run((() -> order.isOpenNowAndReadyForTheCustomer() && ready));
} }"#;
    let options = Options { line_width: line_width(60), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class C {
      void f() {
        add((() -> {
          ping();
        }), 500);
        add(500, ((() -> {
          ping();
        })));
        run((Runnable) (() -> {
          ping();
        }));
        add((new Runnable() {
          public void run() {
            ping();
          }
        }), 500);
        accept(key, (new String[] {
          "north",
          "north-east",
          "east",
          "south-east",
          "south",
        }));
        accept(
          key,
          (new int[] {
            11000, 12000, 13000, 14000, 15000, 16000, 17000,
            18000,
          })
        );
        accept(
          (new int[] {subtotal, shipping, taxes, fees, others})
        );
        add(
          (() -> {
            ping();
          }),
          (ready ? 1 : 2)
        );
        run((() ->
          order.isOpenNowAndReadyForTheCustomer() && ready
        ));
      }
    }
    "#);
}

#[test]
fn parenthesized_functions_count_toward_function_composition() {
    let source = "class C { void f() { twice((() -> ping()), () -> ping()); \
                  compose(first(), g((() -> ping()))); compose(first(), (g(() -> ping()))); \
                  run((() -> ping())); } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        twice(
          (() -> ping()),
          () -> ping()
        );
        compose(
          first(),
          g((() -> ping()))
        );
        compose(
          first(),
          (g(() -> ping()))
        );
        run((() -> ping()));
      }
    }
    ");
}

#[test]
fn comments_inside_an_arguments_parentheses_keep_it_from_grouping() {
    let source = "class C { void f() {
add((/* before */ () -> { ping(); }), 500);
add((() -> { ping(); } /* after */), 500);
add(500, (/* before */ () -> { ping(); }));
add(500, (() -> { ping(); } /* after */));
add((() -> { ping(); }) /* outside */, 500);
add(500, /* outside */ (() -> { ping(); }));
add(500, ((// first
int a) -> { ping(); }));
add((() -> { ping(); /* inside */ }), 500);
} }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        add(
          (/* before */ () -> {
            ping();
          }),
          500
        );
        add(
          (() -> {
            ping();
          } /* after */),
          500
        );
        add(
          500,
          (/* before */ () -> {
            ping();
          })
        );
        add(
          500,
          (() -> {
            ping();
          } /* after */)
        );
        add(
          (() -> {
            ping();
          }) /* outside */,
          500
        );
        add(
          500,
          /* outside */ (() -> {
            ping();
          })
        );
        add(
          500,
          (( // first
            int a
          ) -> {
            ping();
          })
        );
        add((() -> {
          ping(); /* inside */
        }), 500);
      }
    }
    ");
}

#[test]
fn comments_that_lead_the_last_argument_keep_it_from_grouping() {
    // The first comment that ends its line is the last that the argument
    // before takes.
    let source = r#"class C { void f() {
put(500 /* a */
, /* b */
() -> { ping(); });
put(500 /* a */
, // b
() -> { ping(); });
put(500 /* a */ /* b */
, /* c */ /* d */
(() -> { ping(); }));
put(1, 500 /* a */
, /* b */
(Runnable) () -> { ping(); });
put(500 /* a */
, /* b */
new R() { int a; });
put(500 /* a */
, /* b */
"""
text
""");
put(500 /* a */
, () -> { ping(); });
put(500 /* a */, /* b */
() -> { ping(); });
put(
  1, 500 /* a */
     , // b
     () -> { ping(); },
  2, 600, () -> { ping(); });
} }"#;
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        put(
          500 /* a */,
          /* b */
          () -> {
            ping();
          }
        );
        put(
          500 /* a */,
          // b
          () -> {
            ping();
          }
        );
        put(
          500 /* a */ /* b */,
          /* c */ /* d */
          (() -> {
            ping();
          })
        );
        put(
          1,
          500 /* a */,
          /* b */
          (Runnable) () -> {
            ping();
          }
        );
        put(
          500 /* a */,
          /* b */
          new R() {
            int a;
          }
        );
        put(
          500 /* a */,
          /* b */
          """
          text
          """
        );
        put(500 /* a */, () -> {
          ping();
        });
        put(500 /* a */ /* b */, () -> {
          ping();
        });
        put(
          1, 500 /* a */,
            // b
            () -> {
              ping();
            },
          2, 600, () -> {
            ping();
          }
        );
      }
    }
    "#);
}

#[test]
fn comments_that_end_their_line_before_an_item_of_a_filled_line_start_a_line() {
    // `1` takes the first comment that ends its line, and the item after the
    // comma the others.
    let source = r#"class C { void f() {
put(
  1 /* a */
    , /* b */ // c
    two,
  3, two);
put(
  1 /* a */
    , /* b */ // c
    () -> ping(two),
  3, two);
put(
  1 /* a */
    , /* b */ // c
    () -> { ping(two); },
  3, two);
put(
  1 /* a */
    , /* b */ // c
    (Runnable) () -> ping(two),
  3, two);
put(
  1 /* a */
    , /* b */ // c
    new R() { int a; },
  3, two);
put(
  1 /* a */
    , /* b */ // c
    new int[] {1, 2},
  3, two);
put(
  1 /* a */
    , /* b */ // c
    """
    text
    """,
  3, two);
put(
  1 /* a */
    , /* b */
    /* c */
    two,
  3, two);
put(
  1 /* a */
    , /* b */

    two,
  3, two);
}
int[] rows = {
  1 /* a */
    , /* b */
    /* c */
    2,
  3, 4 };
int[] filled = { 1 /* a */
    , /* b */
    /* c */
    2, 3 };
}"#;
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        put(
          1 /* a */,
            /* b */ // c
            two,
          3, two
        );
        put(
          1 /* a */,
            /* b */ // c
            () -> ping(two),
          3, two
        );
        put(
          1 /* a */,
            /* b */ // c
            () -> {
              ping(two);
            },
          3, two
        );
        put(
          1 /* a */,
            /* b */ // c
            (Runnable) () -> ping(two),
          3, two
        );
        put(
          1 /* a */,
            /* b */ // c
            new R() {
              int a;
            },
          3, two
        );
        put(
          1 /* a */,
            /* b */ // c
            new int[] {1, 2},
          3, two
        );
        put(
          1 /* a */,
            /* b */ // c
            """
            text
            """,
          3, two
        );
        put(
          1 /* a */,
            /* b */ /* c */
            two,
          3, two
        );
        put(
          1 /* a */,
            /* b */

            two,
          3, two
        );
      }

      int[] rows = {
        1 /* a */,
          /* b */ /* c */
          2,
        3, 4,
      };
      int[] filled = {
        1 /* a */,
        /* b */ /* c */
        2, 3,
      };
    }
    "#);
}

#[test]
fn a_block_comment_that_ends_its_line_in_a_filled_line_joins_the_item_on_the_second_pass() {
    let source = "class C { void f() {
put(
  1 /* a */
    , /* b */
    two,
  3, two);
put(
  1, 500 /* a */
     , /* b */
     () -> { ping(); },
  2, 600, () -> { ping(); });
}
int[] filled = { 1 /* a */
    , /* b */
    2, 3 };
}";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        put(
          1 /* a */,
            /* b */ two,
          3, two
        );
        put(
          1, 500 /* a */,
            /* b */ () -> {
              ping();
            },
          2, 600, () -> {
            ping();
          }
        );
      }

      int[] filled = {
        1 /* a */,
        /* b */ 2, 3,
      };
    }
    ---------- Not idempotent (second pass) ----------
    class C {
      void f() {
        put(
          1 /* a */, /* b */ two,
          3, two
        );
        put(
          1, 500 /* a */, /* b */ () -> {
              ping();
            },
          2, 600, () -> {
            ping();
          }
        );
      }

      int[] filled = {1 /* a */, /* b */ 2, 3};
    }
    ");
}

#[test]
fn comments_after_a_grouped_arguments_list_stay_after_it() {
    let source = "class C { void f() {
new T(() -> { ping(); }) /* block */ { int a; };
new T(500, (() -> { ping(); })) // line
{ int a; };
new T((new R() { int a; })) /* block */ { int b; };
new T(new R() { int a; }) /* block */ { int b; };
} }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        new T(() -> {
          ping();
        }) /* block */ {
          int a;
        };
        new T(500, (() -> {
          ping();
        })) { // line
          int a;
        };
        new T((new R() {
          int a;
        })) /* block */ {
          int b;
        };
        new T(new R() {
          int a;
        }) /* block */ {
          int b;
        };
      }
    }
    ");
}

#[test]
fn a_cast_before_a_member_breaks_inside_its_parentheses() {
    let source = "class C { void f() { if (x) { if (y) { \
                  MethodBinding[] methodBindings = \
                  ((ReferenceBinding) this.parent1.type.resolvedType).availableMethods(); \
                  Function<Integer, String> methodFunction = \
                  ((ReferenceBinding) this.parent1.type.resolvedType)::name; \
                  Object innerBinding = \
                  ((ReferenceBinding) this.parent1.type.resolvedType).new InnerBinding(); \
                  MethodBinding[] commentedBindings = \
                  ((ReferenceBinding) this.parent1.type.resolvedType // resolved\n).availableMethods(); \
                  MethodBinding[] uncastBindings = \
                  (ReferenceBinding) this.parent1.type.resolvedType.availableMethods(); \
                  int n = ((String) o).length(); } } } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        if (x) {
          if (y) {
            MethodBinding[] methodBindings =
              ((ReferenceBinding) this.parent1.type.resolvedType).availableMethods();
            Function<Integer, String> methodFunction =
              ((ReferenceBinding) this.parent1.type.resolvedType)::name;
            Object innerBinding =
              ((ReferenceBinding) this.parent1.type.resolvedType).new InnerBinding();
            MethodBinding[] commentedBindings = (
              (ReferenceBinding) this.parent1.type.resolvedType // resolved
            ).availableMethods();
            MethodBinding[] uncastBindings =
              (ReferenceBinding) this.parent1.type.resolvedType.availableMethods();
            int n = ((String) o).length();
          }
        }
      }
    }
    ");
}

#[test]
fn binary_and_conditional_member_objects_break_inside_their_parentheses() {
    let source = "class C { void f() { if (x) { \
                  int prefixLength = (\"prefix-for-the-binding-name-\" \
                  + this.parent1.type.resolvedType.name).length(); \
                  int chosenLength = (useTheResolvedType \
                  ? this.parent1.type.resolvedType : fallbackTypeName).length(); \
                  int longerLength = (\"prefix-for-the-binding-name-\" \
                  + this.parent1.type.resolvedType.name + anotherOperandNameForTheBinding).length(); \
                  boolean matches = (bindingForTheResolvedType \
                  instanceof ReferenceBindingForTheType).booleanValue(); \
                  return (useTheResolvedTypeOfTheBinding \
                  ? this.parent1.type.resolvedType.memberOfTheType : fallbackTypeName).length(); \
                  check((useTheResolvedTypeOfTheBinding \
                  ? this.parent1.type.resolvedType.member : fallbackTypeName).length()); \
                  check((useTheResolvedTypeOfTheBinding \
                  ? this.parent1.type.resolvedType.member : fallbackTypeName // fallback\n\
                  ).length()); \
                  if ((useTheResolvedTypeOfTheBinding \
                  ? this.parent1.type.resolvedType.member : fallbackTypeName).flag) {} \
                  if ((useTheResolvedTypeOfTheBinding + this.parent1.type.resolvedType.member \
                  + fallbackTypeName).flag) {} \
                  int sum = this.parent1.type.resolvedType.name.length() \
                  + fallbackTypeName.length() + anotherOperandName.length(); \
                  int n = (a + b).length(); } } }";
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        if (x) {
          int prefixLength =
            ("prefix-for-the-binding-name-" + this.parent1.type.resolvedType.name).length();
          int chosenLength =
            (useTheResolvedType ? this.parent1.type.resolvedType : fallbackTypeName).length();
          int longerLength = (
            "prefix-for-the-binding-name-"
            + this.parent1.type.resolvedType.name
            + anotherOperandNameForTheBinding
          ).length();
          boolean matches =
            (bindingForTheResolvedType instanceof ReferenceBindingForTheType).booleanValue();
          return (
            useTheResolvedTypeOfTheBinding
              ? this.parent1.type.resolvedType.memberOfTheType
              : fallbackTypeName
          ).length();
          check(
            (useTheResolvedTypeOfTheBinding
              ? this.parent1.type.resolvedType.member
              : fallbackTypeName
            ).length()
          );
          check(
            (useTheResolvedTypeOfTheBinding
              ? this.parent1.type.resolvedType.member
              : fallbackTypeName // fallback
            ).length()
          );
          if ((useTheResolvedTypeOfTheBinding
              ? this.parent1.type.resolvedType.member
              : fallbackTypeName).flag) {}
          if ((useTheResolvedTypeOfTheBinding
              + this.parent1.type.resolvedType.member
              + fallbackTypeName).flag) {}
          int sum = this.parent1.type.resolvedType.name.length()
            + fallbackTypeName.length()
            + anotherOperandName.length();
          int n = (a + b).length();
        }
      }
    }
    "#);
}

#[test]
fn binary_prefix_operands_break_inside_their_parentheses() {
    let source = "class C { boolean f() { \
                  boolean skip = !(firstConditionOfTheCheck && secondConditionOfTheCheck.member \
                  || thirdConditionOfTheCheckXY); \
                  long total = -(firstValueOfTheComputation * secondValueOfTheComputation \
                  + thirdValueOfTheComputations); \
                  boolean other = !(someObjectWithAVeryLongName \
                  instanceof SomeVeryLongTypeNameThatIsLongEnoughToBreak); \
                  if (!(firstConditionOfTheCheck && secondConditionOfTheCheck.member \
                  || thirdConditionOfTheCheckXYZW)) { run(); } \
                  if (fromTypeArg != null && !(toTypeArg instanceof WildcardType \
                  && isAssignable(fromTypeArg, toTypeArg, typeVarAssigns, anotherArgument))) \
                  { run(); } \
                  boolean both = !(first && second); \
                  return firstConditionOfTheCheck && secondConditionOfTheCheck.member \
                  || thirdConditionOfTheCheckXYZW; } }";
    // At 90 columns no right side fits on the line after its `=`.
    let options = Options { line_width: line_width(90), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      boolean f() {
        boolean skip = !(
          firstConditionOfTheCheck && secondConditionOfTheCheck.member
          || thirdConditionOfTheCheckXY
        );
        long total = -(
          firstValueOfTheComputation * secondValueOfTheComputation
          + thirdValueOfTheComputations
        );
        boolean other = !(
          someObjectWithAVeryLongName instanceof SomeVeryLongTypeNameThatIsLongEnoughToBreak
        );
        if (!(firstConditionOfTheCheck && secondConditionOfTheCheck.member
            || thirdConditionOfTheCheckXYZW)) {
          run();
        }
        if (fromTypeArg != null
            && !(
              toTypeArg instanceof WildcardType
              && isAssignable(fromTypeArg, toTypeArg, typeVarAssigns, anotherArgument)
            )) {
          run();
        }
        boolean both = !(first && second);
        return firstConditionOfTheCheck && secondConditionOfTheCheck.member
          || thirdConditionOfTheCheckXYZW;
      }
    }
    ");
}

#[test]
fn binary_chains_break_at_every_operator_while_one_operator_keeps_its_sides_together() {
    let source = "class C { void f() { if (x) { \
                  int chosenLength = (\"prefix-for-the-binding-name-\" \
                  + this.parent1.type.resolvedType.name + anotherVeryLong).length(); \
                  boolean matches = (bindingForTheResolvedType \
                  instanceof ReferenceBindingForTheType).booleanValue(); } \
                  int z = someMethodCall(firstArgumentIsLong, secondArgumentIsLonger, \
                  thirdArgumentXxxxxxxxxxxxx, fourthArgument) + bbbb; \
                  call(someMethodCall(firstArgumentIsLong, secondArgumentIsLonger, \
                  thirdArgumentXxxxxxxxxxxxx, fourthArgument) + bbbb + cccc); \
                  call(someMethodCall(firstArgumentIsLong, secondArgumentIsLonger, \
                  thirdArgumentXxxxxxxxxxxxx, fourthArgument) // reason\n + bbbb); \
                  call(computeTheFirstValue(firstArgumentForIt, secondArgumentForIt, \
                  thirdArgumentForItXxxxxxxx, fourthArgumentX) * (bbbb + cccc)); \
                  boolean h = c ? firstExtremelyLongOperandName + secondExtremelyLongOperandName \
                  + thirdExtremelyLongOperandNameXX > 0 : d; \
                  Supplier<Boolean> f = () -> firstExtremelyLongOperandName \
                  + secondExtremelyLongOperandName + thirdExtremelyLongOperandNameXX > 0; \
                  for (; firstExtremelyLongOperandName + secondExtremelyLongOperandName \
                  + thirdExtremelyLongOperandNameXX > 0;) {} } }";
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        if (x) {
          int chosenLength = (
            "prefix-for-the-binding-name-"
            + this.parent1.type.resolvedType.name
            + anotherVeryLong
          ).length();
          boolean matches =
            (bindingForTheResolvedType instanceof ReferenceBindingForTheType).booleanValue();
        }
        int z = someMethodCall(
          firstArgumentIsLong,
          secondArgumentIsLonger,
          thirdArgumentXxxxxxxxxxxxx,
          fourthArgument
        ) + bbbb;
        call(
          someMethodCall(
              firstArgumentIsLong,
              secondArgumentIsLonger,
              thirdArgumentXxxxxxxxxxxxx,
              fourthArgument
            )
            + bbbb
            + cccc
        );
        call(
          someMethodCall(
            firstArgumentIsLong,
            secondArgumentIsLonger,
            thirdArgumentXxxxxxxxxxxxx,
            fourthArgument
          ) // reason
            + bbbb
        );
        call(
          computeTheFirstValue(
              firstArgumentForIt,
              secondArgumentForIt,
              thirdArgumentForItXxxxxxxx,
              fourthArgumentX
            )
            * (bbbb + cccc)
        );
        boolean h = c
          ? firstExtremelyLongOperandName
              + secondExtremelyLongOperandName
              + thirdExtremelyLongOperandNameXX
            > 0
          : d;
        Supplier<Boolean> f = () -> firstExtremelyLongOperandName
            + secondExtremelyLongOperandName
            + thirdExtremelyLongOperandNameXX
          > 0;
        for (
          ;
          firstExtremelyLongOperandName
            + secondExtremelyLongOperandName
            + thirdExtremelyLongOperandNameXX
          > 0;
        ) {}
      }
    }
    "#);
}

#[test]
fn a_left_operand_that_does_not_flatten_keeps_its_own_group() {
    let source = "class C { void f() { \
                  int w = aaaaaaaaaaaaaaaaaaaaaaaaaaaa * bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb / cccccccccccccccccccccccccccc; \
                  boolean e = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa == bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb == ccccccccccccccccccccc; \
                  int s = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa << bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb >> cccccccccccccccccccccc; \
                  int m = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa * bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb * cccccccccccccccccccccc; } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        int w = aaaaaaaaaaaaaaaaaaaaaaaaaaaa * bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
          / cccccccccccccccccccccccccccc;
        boolean e = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa == bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
          == ccccccccccccccccccccc;
        int s = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa << bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
          >> cccccccccccccccccccccc;
        int m = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
          * bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
          * cccccccccccccccccccccc;
      }
    }
    ");
}

#[test]
fn a_chains_first_call_joins_only_a_this_factory_or_short_head_that_starts_its_line() {
    let source = "class C { void f() { \
                  Object a = items.values().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(); \
                  Object b = Stream.of(firstValue).filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries); \
                  Object c = new Foo().aaaaaaaaaaa().bbbbbbbbbbbbbbbbbb().cccccccccccc().dddddddddddddddd().eeeeeeeeeeeeeee(); \
                  Object d = this.entries().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(); \
                  Object e = Outer.this.filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(abc); \
                  Object g = this.items.values().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries); \
                  Object h = Foo.Bar.of(firstValue).filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries); \
                  Object i = super.entries().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(); \
                  Object j = ((Foo) value)[0].entries().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(); \
                  Object k = (items).values.entries().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(); \
                  ab.values().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).collectAll(values); \
                  abc.values().filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).collectAll(xs); } }";
    // At 90 columns no right side fits on the line after its `=`.
    let options = Options { line_width: line_width(90), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Object a = items
          .values()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList();
        Object b = Stream.of(firstValue)
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries);
        Object c = new Foo()
          .aaaaaaaaaaa()
          .bbbbbbbbbbbbbbbbbb()
          .cccccccccccc()
          .dddddddddddddddd()
          .eeeeeeeeeeeeeee();
        Object d = this.entries()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList();
        Object e = Outer.this.filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList(abc);
        Object g = this.items
          .values()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries);
        Object h = Foo.Bar.of(firstValue)
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries);
        Object i = super
          .entries()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList();
        Object j = ((Foo) value)[0]
          .entries()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList();
        Object k = (items).values
          .entries()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList();
        ab.values()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .collectAll(values);
        abc
          .values()
          .filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .collectAll(xs);
      }
    }
    ");
}

#[test]
fn a_chain_merged_into_its_head_with_one_call_left_breaks_inside_the_arguments() {
    let source = "class C { void f() { \
                  Object a = Stream.of(firstValueForTheStreamThatIsLong).filterTheEntries(predicateForTheEntriesThatIsLongerThanTheLineBelowTheHeadHasRoomFor); } }";
    // At 90 columns the right side does not fit on the line after the `=`,
    // and the last call does not fit on a line of its own.
    let options = Options { line_width: line_width(90), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Object a = Stream.of(firstValueForTheStreamThatIsLong).filterTheEntries(
          predicateForTheEntriesThatIsLongerThanTheLineBelowTheHeadHasRoomFor
        );
      }
    }
    ");
}

#[test]
fn the_fields_between_two_calls_break_with_the_next_call() {
    let source = "class C { void f() { \
                  Object a = foo().x.y.filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).toList(abc); \
                  Object b = items.values().x.y.filterTheEntries(predicateForEntries).mapEachEntry(mapperForEntries).f(); } }";
    // At 90 columns no right side fits on the line after its `=`.
    let options = Options { line_width: line_width(90), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Object a = foo()
          .x.y.filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .toList(abc);
        Object b = items
          .values()
          .x.y.filterTheEntries(predicateForEntries)
          .mapEachEntry(mapperForEntries)
          .f();
      }
    }
    ");
}

#[test]
fn a_chain_of_more_than_two_calls_with_a_complex_argument_breaks_even_when_it_fits() {
    let source = "class C { void f() { \
                  Object a = items.map(x -> x.value()).filter(y -> y.ok()).count(); \
                  Object s = items.map(value).filter(okay).count(); } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        Object a = items
          .map(x -> x.value())
          .filter(y -> y.ok())
          .count();
        Object s = items.map(value).filter(okay).count();
      }
    }
    ");
}

#[test]
fn a_chain_of_more_than_two_calls_breaks_on_an_argument_that_is_not_small() {
    let source = r#"class C { void f() {
x.f(a.b.c).g().h();
x.f(this.size.value).g().h();
x.f(index + 1).g().h();
x.f(owner.find(a, b)).g().h();
x.f(new Order(id)).g().h();
x.f(values[i]).g().h();
x.f(-(int) count, !done).g().h();
x.f(String[]::new).g().h();
x.f(value instanceof Order).g().h();
x.f(Order.class).g().h();
x.f(new ArrayList<>()).g().h();
x.f(new String[0]).g().h();
x.f((index + 1)).g().h();
x.f(a.b.c.d).g().h();
x.f(a + b + c).g().h();
x.f(owner.find(id).name()).g().h();
x.f(find(a, b, c)).g().h();
x.f(find(order.id())).g().h();
x.f(values[i + 1]).g().h();
x.f(new int[] {1}).g().h();
x.f(ready ? a : b).g().h();
assertThat(map.headMap("two", false).values()).containsExactly(3, 5).inOrder();
name = map.get(index + 1).trim().strip();
} }"#;
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        x.f(a.b.c).g().h();
        x.f(this.size.value).g().h();
        x.f(index + 1).g().h();
        x.f(owner.find(a, b)).g().h();
        x.f(new Order(id)).g().h();
        x.f(values[i]).g().h();
        x.f(-(int) count, !done).g().h();
        x.f(String[]::new).g().h();
        x.f(value instanceof Order).g().h();
        x.f(Order.class).g().h();
        x.f(new ArrayList<>()).g().h();
        x.f(new String[0]).g().h();
        x.f((index + 1)).g().h();
        x.f(a.b.c.d)
          .g()
          .h();
        x.f(a + b + c)
          .g()
          .h();
        x.f(owner.find(id).name())
          .g()
          .h();
        x.f(find(a, b, c))
          .g()
          .h();
        x.f(find(order.id()))
          .g()
          .h();
        x.f(values[i + 1])
          .g()
          .h();
        x.f(new int[] {1})
          .g()
          .h();
        x.f(ready ? a : b)
          .g()
          .h();
        assertThat(map.headMap("two", false).values())
          .containsExactly(3, 5)
          .inOrder();
        name = map.get(index + 1).trim().strip();
      }
    }
    "#);
}

#[test]
fn a_chain_breaks_when_its_head_breaks() {
    let source = "class C { void f() { \
                  Object h = new Runnable() { public void run() { work(); } }.toString().trim(); \
                  Object t = \"\"\"\n        text\n        \"\"\".strip().trim(); } }";
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        Object h = new Runnable() {
            public void run() {
              work();
            }
          }
          .toString()
          .trim();
        Object t = """
          text
          """
          .strip()
          .trim();
      }
    }
    "#);
}

#[test]
fn closing_brackets_move_in_before_a_line_indented_further() {
    // The design's examples at a width of 40 past the method body's indent.
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    let examples = [
        "class A {
  void m() {
    assertThat(
      totalFor(order, customer, region)
    ).isEqualTo(expected);
    supplyAsync(() -> {
      return totalFor(order);
    }).thenAccept(total -> {
      charge(customer, total);
    });
    return countOf(
      order.customer(),
      order.region()
    ) > limit && isPaid(order);
    boolean deliverable =
      isEligibleForTheRegion(
        order.customer()
      ) && inStock;
  }
}
",
        "class A {
  void m() {
    assertThat(
        totalFor(order, customer, region)
      )
      .isPositive()
      .isEqualTo(expected);
    assertThat(
        totalFor(order, customer, region)
      )
      .isBetween(
        lowestExpectedTotal,
        highestExpectedTotal
      )
      .isEqualTo(expected);
  }
}
",
        "class A {
  void m() {
    if (findDeclaredMethod(
      enumType,
      \"valueOf\"
    ).isStatic()) {
      register(enumType);
    }
    if (findDeclaredMethod(
          enumType,
          \"valueOf\"
        ) == null) {
      return;
    }
    if (findDeclaredMethod(
          enumType,
          \"valueOf\"
        ).isStatic()
        && ready) {
      register(enumType);
    }
    if (isShippable(
      order.customer(),
      order.region()
    )) return ship(order);
  }
}
",
        "class A {
  void m() {
    return linesOf(
        order.customer(),
        order.region()
      ).size()
      > limitFor(order.region());
  }
}
",
        "class A {
  void m() {
    return isShippable(
      order.customer(),
      order.region()
    ) ? ship(order) : hold(order);
    return countOf(
        order.customer(),
        order.region()
      ) > limit && ready
      ? SHIP
      : HOLD;
  }
}
",
    ];
    assert_examples_print_as_shown(&examples, &options);
}

#[test]
fn an_operator_after_closing_brackets_takes_its_own_line_before_an_operand_that_is_not_small() {
    let source = "class A { void m() { \
                  return ready && isShippable(order.customerOfIt(), order.regionOfIt()) && isPaid(order.customerOfIt(), order.regionOfIt()); \
                  boolean deliverable = isEligibleForTheRegion(order.customer()) && isInStock(order.customer()); \
                  total = countOf(order.customer(), order.region()) + priceOf(order.customer()); \
                  return isShippable(order.customer(), order.region()) instanceof Order shipped; \
                  return isShippable(order.customer(), order.region()) instanceof Order(var customer); \
                  return countOf(order.customer(), order.region()) /* c */ > limitFor(order.region()); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return ready
          && isShippable(
            order.customerOfIt(),
            order.regionOfIt()
          )
          && isPaid(
            order.customerOfIt(),
            order.regionOfIt()
          );
        boolean deliverable =
          isEligibleForTheRegion(
            order.customer()
          )
          && isInStock(order.customer());
        total = countOf(
            order.customer(),
            order.region()
          )
          + priceOf(order.customer());
        return isShippable(
          order.customer(),
          order.region()
        ) instanceof Order shipped;
        return isShippable(
            order.customer(),
            order.region()
          )
          instanceof Order(var customer);
        return countOf(
            order.customer(),
            order.region()
          ) /* c */
          > limitFor(order.region());
      }
    }
    ");
}

#[test]
fn closing_brackets_that_end_a_chain_keep_the_code_after_them() {
    // Only closing brackets that start the last line keep the operator after
    // them; after a chain's last call that stays on one line, or a chain of
    // two calls broken between them, the operator joins where it fits.
    let source = "class A { void m() { \
                  boolean over = new Total(order.customer(), order.region()).value() > limitFor(order.region()); \
                  return this.linesOf(order.customer(), order.region()).size() > limitFor(order.region()); \
                  return (ready ? SHIP : HOLD).matches(order.customer(), order.region()) ? order : null; \
                  return (ready ? SHIPPING : HOLDING).matches(order.customer(), order.region()) ? order : null; \
                  return order.lines().stream().anyMatch(line -> line.isPaidBy(order.customer())) || isOverdue(order.customer()); \
                  return order.lines().stream().anyMatch(line -> line.isPaidBy(order.customer())) || ready; \
                  return order.isPaidBy(order.customer(), order.region()) == false || isOverdue(it.x()); \
                  return order.lines().stream().anyMatch(line -> line.isPaidBy(order.customer())) == false || isOverdue(it.x()); \
                  return order.lines().stream().filter(Line::isPaid).anyMatch(due) || isOverdue(it.x()); \
                  return Lines.of(order.customer()).equals(totalsOf(order.region())) && count == 1 && isPaid(order.customer()); \
                  boolean same = this.linesOf(order.customer(), order.region()).equals(totalsOf(order.customer(), order.region())) || isEmpty(order.lines()); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        boolean over = new Total(
            order.customer(),
            order.region()
          ).value()
          > limitFor(order.region());
        return this.linesOf(
            order.customer(),
            order.region()
          ).size()
          > limitFor(order.region());
        return (ready ? SHIP : HOLD).matches(
          order.customer(),
          order.region()
        ) ? order : null;
        return (ready
          ? SHIPPING
          : HOLDING
        ).matches(
          order.customer(),
          order.region()
        ) ? order : null;
        return order.lines().stream()
          .anyMatch(line ->
            line.isPaidBy(order.customer())
          )
          || isOverdue(order.customer());
        return order.lines().stream()
          .anyMatch(line ->
            line.isPaidBy(order.customer())
          ) || ready;
        return order.isPaidBy(
            order.customer(),
            order.region()
          ) == false
          || isOverdue(it.x());
        return order.lines().stream()
          .anyMatch(line ->
            line.isPaidBy(order.customer())
          ) == false
          || isOverdue(it.x());
        return order.lines().stream()
          .filter(Line::isPaid)
          .anyMatch(due) || isOverdue(it.x());
        return Lines.of(order.customer())
          .equals(totalsOf(order.region()))
          && count == 1
          && isPaid(order.customer());
        boolean same = this.linesOf(
            order.customer(),
            order.region()
          ).equals(totalsOf(
            order.customer(),
            order.region()
          ))
          || isEmpty(order.lines());
      }
    }
    ");
}

#[test]
fn a_conditional_takes_its_own_lines_after_closing_brackets_where_it_does_not_fit_whole() {
    let source = "class A { void m() { \
                  return isShippable(order.customer(), order.region()) ? ship(order, region) : hold(order.customer()); \
                  return isShippable(order.customer(), order.region()) ? shipTheOrderNow : holdTheOrderForLater; \
                  return isShippable(order.customer(), order.region()) ? \"\"\"\n    Paid\n    \"\"\" : name; \
                  return isShippableToTheRegion(order) && isPaidByTheCustomer(order) ? SHIP : HOLD; \
                  shipping = (isShippable(order) || isPaid(order)) ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        return isShippable(
            order.customer(),
            order.region()
          )
          ? ship(order, region)
          : hold(order.customer());
        return isShippable(
            order.customer(),
            order.region()
          )
          ? shipTheOrderNow
          : holdTheOrderForLater;
        return isShippable(
            order.customer(),
            order.region()
          )
          ? """
            Paid
            """
          : name;
        return isShippableToTheRegion(order)
            && isPaidByTheCustomer(order)
          ? SHIP
          : HOLD;
        shipping =
          (isShippable(order) || isPaid(order))
            ? SHIP
            : HOLD;
      }
    }
    "#);
}

#[test]
fn a_conditional_stays_after_an_operator_that_stays_after_closing_brackets() {
    // The `?` stays where an `&&` in its place would, and where it fits
    // after the right side. Where the brackets fit on their line, they stay
    // flat and the operators break as without them.
    let source = "class A { void m() { \
                  return countOf(order.customer(), order.region()) > limit ? SHIP : HOLD; \
                  return countOf(order.customer(), o.r()) > limitOfIt ? SHIP : HOLD; \
                  return countOf(order.customer(), o.r()) > limitOfIt && ready; \
                  return (int) countOf(order.customer(), o.r()) > limitOfIt ? SHIP : HOLD; \
                  return isShippable(order.customer(), order.region()) instanceof Order o ? SHIP : HOLD; \
                  return countOf(order.customer(), order.region()) > limit ? shipTheOrderNow : holdTheOrder; \
                  return countOf(order.customer(), order.region()) > limit /* c */ ? SHIP : HOLD; \
                  return countOf(order.customer(), order.region()) > limitFor(theRegion, x) ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return countOf(
          order.customer(),
          order.region()
        ) > limit ? SHIP : HOLD;
        return countOf(order.customer(), o.r())
            > limitOfIt
          ? SHIP
          : HOLD;
        return countOf(order.customer(), o.r())
            > limitOfIt && ready;
        return (int) countOf(
          order.customer(),
          o.r()
        ) > limitOfIt ? SHIP : HOLD;
        return isShippable(
          order.customer(),
          order.region()
        ) instanceof Order o ? SHIP : HOLD;
        return countOf(
            order.customer(),
            order.region()
          ) > limit
          ? shipTheOrderNow
          : holdTheOrder;
        return countOf(
            order.customer(),
            order.region()
          ) > limit /* c */
          ? SHIP
          : HOLD;
        return countOf(
            order.customer(),
            order.region()
          ) > limitFor(theRegion, x)
          ? SHIP
          : HOLD;
      }
    }
    ");
}

#[test]
fn a_conditional_stays_after_the_closing_brackets_of_a_chain_of_two_calls() {
    // The second call stays after the head's brackets, and the `?` after it
    // where an `&&` in its place would stay. Where the head fits on its line,
    // the chain breaks before its second call instead. A second call that
    // fits on that line only without the `? :` does not break to make room
    // for it.
    let source = "class A { void m() { \
                  return linesOf(order.customer(), order.region()).size() ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limit ? SHIP : HOLD; \
                  return !linesOf(order.customer(), order.region()).isEmpty() ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() && ready; \
                  return linesOf(order.customer(), o.r()).size() > limitOf ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limit ? shipTheOrderNow : holdTheOrder; \
                  return linesOf(order.customer(), order.region()).size(order.x(), order.y()) > limit ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).anyMatch(o -> o.isLate()) ? SHIP : HOLD; \
                  return (int) linesOf(order.customer(), order.region()).size() > limit ? SHIP : HOLD; \
                  return -linesOf(order.customer(), order.region()).size() > limit ? SHIP : HOLD; \
                  return (int) linesOf(order.customer(), order.region()).size() ? shipTheOrderNow : holdTheOrder; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return linesOf(
          order.customer(),
          order.region()
        ).size() ? SHIP : HOLD;
        return linesOf(
          order.customer(),
          order.region()
        ).size() > limit ? SHIP : HOLD;
        return !linesOf(
          order.customer(),
          order.region()
        ).isEmpty() ? SHIP : HOLD;
        return linesOf(
          order.customer(),
          order.region()
        ).size() && ready;
        return linesOf(order.customer(), o.r())
          .size() > limitOf
          ? SHIP
          : HOLD;
        return linesOf(
            order.customer(),
            order.region()
          ).size() > limit
          ? shipTheOrderNow
          : holdTheOrder;
        return linesOf(
            order.customer(),
            order.region()
          ).size(order.x(), order.y()) > limit
          ? SHIP
          : HOLD;
        return linesOf(
            order.customer(),
            order.region()
          ).anyMatch(o -> o.isLate())
          ? SHIP
          : HOLD;
        return (int) linesOf(
          order.customer(),
          order.region()
        ).size() > limit ? SHIP : HOLD;
        return -linesOf(
          order.customer(),
          order.region()
        ).size() > limit ? SHIP : HOLD;
        return (int) linesOf(
            order.customer(),
            order.region()
          ).size()
          ? shipTheOrderNow
          : holdTheOrder;
      }
    }
    ");
}

#[test]
fn a_chain_of_one_call_keeps_its_call_flat_after_its_heads_closing_brackets() {
    // The code after the chain stays after the call, which stays after the
    // head's brackets, where it fits there. The call breaks only where it
    // does not fit on its line, or the head stays flat, never to make room
    // for that code, which otherwise takes its own line.
    let source = "class A { void m() { \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) ? SHIP : HOLD; \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) && ready; \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) && readyNow; \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) > limit ? SHIP : HOLD; \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) instanceof Shipped s; \
                  return new Total(order.c()).value(order.xxxxxxx(), order.yy()) ? SHIP : HOLD; \
                  return new Total(order.c()).value(order.xxxxxxx(), order.yy()) && ready; \
                  return new Total(order.customer(), order.region()).value(order.xxxxxxxxxxxxx(), order.yyyyyyyyyyyyy()) ? SHIP : HOLD; \
                  return new Total(order.customer(), order.region()).value(order.customerName(), order.regionCode()) && ready; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return new Total(
            order.customer(),
            order.region()
          ).value(order.x(), order.y())
          ? SHIP
          : HOLD;
        return new Total(
          order.customer(),
          order.region()
        ).value(order.x(), order.y()) && ready;
        return new Total(
            order.customer(),
            order.region()
          ).value(order.x(), order.y())
          && readyNow;
        return new Total(
            order.customer(),
            order.region()
          ).value(order.x(), order.y()) > limit
          ? SHIP
          : HOLD;
        return new Total(
            order.customer(),
            order.region()
          ).value(order.x(), order.y())
          instanceof Shipped s;
        return new Total(order.c()).value(
          order.xxxxxxx(),
          order.yy()
        ) ? SHIP : HOLD;
        return new Total(order.c()).value(
          order.xxxxxxx(),
          order.yy()
        ) && ready;
        return new Total(
          order.customer(),
          order.region()
        ).value(
          order.xxxxxxxxxxxxx(),
          order.yyyyyyyyyyyyy()
        ) ? SHIP : HOLD;
        return new Total(
          order.customer(),
          order.region()
        ).value(
          order.customerName(),
          order.regionCode()
        ) && ready;
      }
    }
    ");
}

#[test]
fn a_call_after_closing_brackets_stays_flat_before_an_operator_on_its_own_line() {
    // Where an operator does not fit after the call with the code after it,
    // it takes its own line, and the call breaks only where it, or that
    // operator's line, does not fit.
    let source = "class A { void m() { \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) instanceof Shipped s ? SHIP : HOLD; \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) > limitFor && ready; \
                  return Total.of(o -> { ship(o); }).value(order.x(), order.y()) instanceof Shipped ? SHIP : HOLD; \
                  return (Total) new Total(order.customer(), order.region()).value(order.x(), order.y()) instanceof Shipped s ? SHIP : HOLD; \
                  return new Total(order.customer(), order.region()).value(order.xxxxxxxxxxxxx(), order.yyyyyyyyyyyyy()) instanceof Shipped s ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return new Total(
              order.customer(),
              order.region()
            ).value(order.x(), order.y())
            instanceof Shipped s
          ? SHIP
          : HOLD;
        return new Total(
              order.customer(),
              order.region()
            ).value(order.x(), order.y())
            > limitFor
          && ready;
        return Total.of(o -> {
              ship(o);
            }).value(order.x(), order.y())
            instanceof Shipped
          ? SHIP
          : HOLD;
        return (Total) new Total(
              order.customer(),
              order.region()
            ).value(order.x(), order.y())
            instanceof Shipped s
          ? SHIP
          : HOLD;
        return new Total(
          order.customer(),
          order.region()
        ).value(
          order.xxxxxxxxxxxxx(),
          order.yyyyyyyyyyyyy()
        ) instanceof Shipped s ? SHIP : HOLD;
      }
    }
    ");
    // The operator's line is 49 columns, and 50 with one more letter.
    let source = "class A { void m() { \
                  return Total.of(o -> { ship(o); }).value(order.x(), order.y()) == limitForTheRegionOfTheCustomer ? SHIP : HOLD; \
                  return Total.of(o -> { ship(o); }).value(order.x(), order.y()) == limitForTheRegionOfTheCustomers ? SHIP : HOLD; \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) == limitForTheRegionOfTheCustomers ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(49), indent_width: indent_width(4), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
        void m() {
            return Total.of(o -> {
                        ship(o);
                    }).value(order.x(), order.y())
                    == limitForTheRegionOfTheCustomer
                ? SHIP
                : HOLD;
            return Total.of(o -> {
                    ship(o);
                }).value(
                    order.x(),
                    order.y()
                ) == limitForTheRegionOfTheCustomers
                ? SHIP
                : HOLD;
            return new Total(
                    order.customer(),
                    order.region()
                ).value(
                    order.x(),
                    order.y()
                ) == limitForTheRegionOfTheCustomers
                ? SHIP
                : HOLD;
        }
    }
    ");
}

#[test]
fn a_chain_of_two_calls_keeps_the_code_after_its_last_calls_closing_brackets() {
    // Where the chain breaks inside its last call, the brackets move in only
    // to line up with code after them that takes its own line.
    let source = "class A { void m() { \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yy()) && ready; \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yyyyyyyyyyyyyyy()) ? SHIP : HOLD; \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yyyyyyyyyyyyyyy()) == null && ready; \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yyyyyyyyyyyyyyy()) == null ? SHIP : HOLD; \
                  return (int) Total.of(order.c()).value(order.xxxxxxx(), order.yy()) > limit; \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yyyyyyyyyyyyyyy()) && readyToShipTodayOrTomorrowMorningA; \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yyyyyyyyyyyyyyy()) ? shipTheOrderToTheCustomerToday : holdTheOrder; \
                  return Total.of(order.c()).value(order.xxxxxxx(), order.yy()) ? SHIP : HOLD; \
                  return Total.of(order.c()).value(order.xxx()) && ready; \
                  return Total.of(order.customer(), order.region()).value(order.customerName(), order.regionCode()) == null ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return Total.of(order.c()).value(
          order.xxxxxxx(),
          order.yy()
        ) && ready;
        return Total.of(order.c()).value(
          order.xxxxxxx(),
          order.yyyyyyyyyyyyyyy()
        ) ? SHIP : HOLD;
        return Total.of(order.c()).value(
          order.xxxxxxx(),
          order.yyyyyyyyyyyyyyy()
        ) == null && ready;
        return Total.of(order.c()).value(
          order.xxxxxxx(),
          order.yyyyyyyyyyyyyyy()
        ) == null ? SHIP : HOLD;
        return (int) Total.of(order.c()).value(
          order.xxxxxxx(),
          order.yy()
        ) > limit;
        return Total.of(order.c()).value(
          order.xxxxxxx(),
          order.yyyyyyyyyyyyyyy()
        ) && readyToShipTodayOrTomorrowMorningA;
        return Total.of(order.c()).value(
            order.xxxxxxx(),
            order.yyyyyyyyyyyyyyy()
          )
          ? shipTheOrderToTheCustomerToday
          : holdTheOrder;
        return Total.of(order.c())
          .value(order.xxxxxxx(), order.yy())
          ? SHIP
          : HOLD;
        return Total.of(order.c())
          .value(order.xxx()) && ready;
        return Total.of(
          order.customer(),
          order.region()
        ).value(
          order.customerName(),
          order.regionCode()
        ) == null ? SHIP : HOLD;
      }
    }
    ");
}

#[test]
fn the_code_after_a_chain_of_two_calls_follows_its_brackets_after_a_head_without_arguments() {
    // A text block that ends the head's arguments leaves it no brackets to
    // break either, and the last call after it breaks only where it does not
    // fit. Where each call fits on a line, the chain breaks between them.
    let source = "class A { void m() { \
                  return getOrders().reduce(order.customer(), order.region(), a) > limitFor(order.region()); \
                  return this.orders().reduce(order.customer(), order.region(), a) ? ship(order.region()) : hold(order.region()); \
                  return getOrders().reduce(order.customer(), order.region(), a) ? SHIP : HOLD; \
                  return getOrders().reduce(order.customer(), order.region(), a) > limit ? SHIP : HOLD; \
                  return -getOrders().reduce(order.customer(), order.region(), a) > limitFor(order.region()); \
                  return (int) getOrders().reduce(order.customer(), order.region(), a) > limitFor(order.region()); \
                  if (getOrders().reduce(order.customer(), order.region(), a) > limitFor(order.region())) { ship(order); } \
                  return getOrders().reduce(order.customer(), order.region(), a) instanceof OrdersOfTheRegion shippable; \
                  return ordersOf(\"\"\"\n  late\n  \"\"\").reduce(order.customer(), order.region(), a) > limitFor(order.region()); \
                  return ordersOf(\"\"\"\n  late\n  \"\"\").reduce(order.customers()) > limit; \
                  return getOrders().reduce(order.customer()) > limitFor(order.region()); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        return getOrders().reduce(
            order.customer(),
            order.region(),
            a
          )
          > limitFor(order.region());
        return this.orders().reduce(
            order.customer(),
            order.region(),
            a
          )
          ? ship(order.region())
          : hold(order.region());
        return getOrders().reduce(
          order.customer(),
          order.region(),
          a
        ) ? SHIP : HOLD;
        return getOrders().reduce(
          order.customer(),
          order.region(),
          a
        ) > limit ? SHIP : HOLD;
        return -getOrders().reduce(
            order.customer(),
            order.region(),
            a
          )
          > limitFor(order.region());
        return (int) getOrders().reduce(
            order.customer(),
            order.region(),
            a
          )
          > limitFor(order.region());
        if (getOrders().reduce(
              order.customer(),
              order.region(),
              a
            )
            > limitFor(order.region())) {
          ship(order);
        }
        return getOrders().reduce(
          order.customer(),
          order.region(),
          a
        ) instanceof OrdersOfTheRegion
          shippable;
        return ordersOf("""
          late
          """).reduce(
            order.customer(),
            order.region(),
            a
          )
          > limitFor(order.region());
        return ordersOf("""
          late
          """).reduce(order.customers())
          > limit;
        return getOrders()
          .reduce(order.customer())
          > limitFor(order.region());
      }
    }
    "#);
}

#[test]
fn closing_brackets_that_end_a_chain_on_one_line_move_in_before_an_operator_that_does_not_fit() {
    // Where the first line does not fit, the chain breaks before its calls as
    // without code after it, and its last call stays flat where it fits.
    let source = "class A { void m() { \
                  return orders.pending().each(order -> { ship(order); }) > limitForTheRegionOfTheCustomerInAll; \
                  return orders.pending().each(order -> { ship(order); }) > limitForTheOrdersOfTheCustomerHere; \
                  return orders.pending().each(order -> { ship(order); }) && ready; \
                  return -orders.pending().each(order -> { ship(order); }) > limitForTheRegionOfTheCustomerInAll; \
                  return (x = shop.open().each(order -> { ship(order); })) > limitForTheRegionOfTheCustomerInTotal; \
                  boolean x = o.pending().each(order -> { ship(order); }) == limitForTheRegionOfTheCustomerInTotal; \
                  go(orders.pending().each(new Handler() { void ship() {} }) > limitForTheRegionOfTheCustomerInTotal); \
                  return ordersOfTheRegion.pending().each(order -> { ship(order); }) && ready && inStock; \
                  return ordersOfTheRegion.pending().each(order -> { ship(order); }) ? SHIP : HOLD; \
                  return orders.each(order -> { ship(order); }).any(order -> order.isLateFor(region)) > limit; \
                  return (int) orders.pending().each(order -> { ship(order); }) > limitOfAll; \
                  return o.all().any(o -> o.isLate()) > limitForTheOrders; \
                  return orders.pending().each(order -> { ship(order); }) // c
                  > limit; } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return orders.pending().each(order -> {
            ship(order);
          })
          > limitForTheRegionOfTheCustomerInAll;
        return orders.pending().each(order -> {
          ship(order);
        }) > limitForTheOrdersOfTheCustomerHere;
        return orders.pending().each(order -> {
          ship(order);
        }) && ready;
        return -orders.pending().each(order -> {
            ship(order);
          })
          > limitForTheRegionOfTheCustomerInAll;
        return (x = shop.open().each(order -> {
            ship(order);
          }))
          > limitForTheRegionOfTheCustomerInTotal;
        boolean x = o.pending().each(order -> {
            ship(order);
          })
          == limitForTheRegionOfTheCustomerInTotal;
        go(
          orders.pending().each(new Handler() {
              void ship() {}
            })
            > limitForTheRegionOfTheCustomerInTotal
        );
        return ordersOfTheRegion
          .pending()
          .each(order -> {
            ship(order);
          })
          && ready
          && inStock;
        return ordersOfTheRegion
          .pending()
          .each(order -> {
            ship(order);
          }) ? SHIP : HOLD;
        return orders
          .each(order -> {
            ship(order);
          })
          .any(order -> order.isLateFor(region))
          > limit;
        return (int) orders
          .pending()
          .each(order -> {
            ship(order);
          }) > limitOfAll;
        return o.all().any(o -> o.isLate())
          > limitForTheOrders;
        return orders.pending().each(order -> {
          ship(order);
        }) // c
          > limit;
      }
    }
    ");
}

#[test]
fn a_chain_of_two_calls_keeps_its_call_flat_after_a_head_that_breaks() {
    // As after a head that breaks for its width, the last call breaks only
    // where it does not fit, not to make room for the code after it.
    let source = "class A { void m() { \
                  return Total.of(o -> { ship(o); }).value(order.x(), order.y()) && ready; \
                  return Total.of(o -> { ship(o); }).value(order.x()) && ready; \
                  return Total.of(o -> { ship(o); }).value(order.xxxxxxx(), order.yyyyy()) && ready; \
                  boolean shippable = Total.of(/* c */ order.c()).value(new int[] {1, 2, 3}) && ready; } }";
    let options =
        Options { line_width: line_width(38), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return Total.of(o -> {
            ship(o);
          }).value(order.x(), order.y())
          && ready;
        return Total.of(o -> {
          ship(o);
        }).value(order.x()) && ready;
        return Total.of(o -> {
          ship(o);
        }).value(
          order.xxxxxxx(),
          order.yyyyy()
        ) && ready;
        boolean shippable = Total.of(
            /* c */ order.c()
          ).value(new int[] {1, 2, 3})
          && ready;
      }
    }
    ");
}

#[test]
fn a_conditional_stays_after_the_closing_brackets_of_the_last_call_of_a_chain() {
    // The `?` stays where an `&&` in its place would: after the brackets
    // that end the last call's arguments where they break without it. Where
    // the call fits on its line, the operators take lines of their own. An
    // operator that does not fit there takes its own line where the brackets
    // line up with it, and stays where its line would start past them, as an
    // operand's own does. All the same behind a prefix operator or a cast.
    let source = "class A { void m() { \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) ? SHIP : HOLD; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) && ready; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limit ? SHIP : HOLD; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) ? shipTheOrderNow : holdIt; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) && ready ? SHIP : HOLD; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLate()) ? SHIP : HOLD; \
                  return -orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) ? SHIP : HOLD; \
                  return (Boolean) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) ? SHIP : HOLD; \
                  return (Boolean) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limit ? SHIP : HOLD; \
                  return (Boolean) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLate()) ? SHIP : HOLD; \
                  return -orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()); \
                  return (int) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()); \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitForTheRegionOfTheCustomerInTot; \
                  return -orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitForTheRegionOfTheCustomerInTot; \
                  return (int) (long) ordersOfTheRegion.reduce(order.customer(), order.region()) ? SHIP : HOLD; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitForTheRegionOfTheCustomerInTotal ? SHIP : HOLD; \
                  return -orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitForTheRegionOfTheCustomerInTotal && ready; \
                  boolean isDeliverableToTheRegion = (int) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitForTheRegionOfTheCustomerInT && ready; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) ? SHIP : HOLD;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) && ready;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) > limit ? SHIP : HOLD;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) ? shipTheOrderNow : holdIt;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) && ready
          ? SHIP
          : HOLD;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order -> order.isLate())
          ? SHIP
          : HOLD;
        return -orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) ? SHIP : HOLD;
        return (Boolean) orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) ? SHIP : HOLD;
        return (Boolean) orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) > limit ? SHIP : HOLD;
        return (Boolean) orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order -> order.isLate())
          ? SHIP
          : HOLD;
        return -orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          )
          > limitFor(order.region());
        return (int) orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          )
          > limitFor(order.region());
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          )
          > limitForTheRegionOfTheCustomerInTot;
        return -orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          )
          > limitForTheRegionOfTheCustomerInTot;
        return (int) (long)
          ordersOfTheRegion.reduce(
            order.customer(),
            order.region()
          ) ? SHIP : HOLD;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) > limitForTheRegionOfTheCustomerInTotal
          ? SHIP
          : HOLD;
        return -orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ) > limitForTheRegionOfTheCustomerInTotal
          && ready;
        boolean isDeliverableToTheRegion =
          (int) orders.stream()
            .filter(order -> order.isOpen())
            .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitForTheRegionOfTheCustomerInT
          && ready;
      }
    }
    ");
}

#[test]
fn closing_brackets_of_the_last_call_of_a_chain_line_up_with_an_operator_nested_in_another() {
    // An operand's own operator indents past the chain's calls, so the
    // brackets before it move in with the lines inside them, and the comments
    // before the call stay, and break no arguments that fit. After a break
    // after a cast's `)`, the calls indent past the cast already. Where only
    // the last call breaks, its brackets move in from the chain's first line.
    let source = "class A { void m() { \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready; \
                  return -orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready; \
                  return (int) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready; \
                  return (ShippableOrderPolicyHolders) orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready; \
                  return (ShippableOrderPolicyHolders) orders.pending().each(order -> { ship(order); }) > limitFor(order.region()) ? SHIP : HOLD; \
                  return orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready ? SHIP : HOLD; \
                  boolean isLate = orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready; \
                  boolean isLateForTheCustomerOfTheOrder = orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt()) > limitFor(order.region()) && ready; \
                  return orders.pending().each(order -> { ship(order); }) > limitFor(order.region()); \
                  return orders.pending().each(order -> { ship(order); }) > limitFor(order.region()) && ready; \
                  return orders.stream().sorted() /* by date */\n.totalFor(order.customer(), order.region(), a) > limitFor(order.region()) && ready; \
                  return orders.stream().sorted()\n// by date\n.totalFor(order.customer(), order.region(), a) > limitFor(order.region()) && ready; \
                  return orders.stream().sorted()\n// by date\n.sum(a, b) > limitFor(order.region()) && ready; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitFor(order.region()) && ready;
        return -orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitFor(order.region()) && ready;
        return (int) orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitFor(order.region()) && ready;
        return (ShippableOrderPolicyHolders)
          orders.stream()
            .filter(order -> order.isOpen())
            .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitFor(order.region()) && ready;
        return (ShippableOrderPolicyHolders)
          orders.pending().each(order -> {
              ship(order);
            })
            > limitFor(order.region())
          ? SHIP
          : HOLD;
        return orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
                order.isLateForTheCustomerOfIt()
              )
              > limitFor(order.region())
            && ready
          ? SHIP
          : HOLD;
        boolean isLate = orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitFor(order.region()) && ready;
        boolean isLateForTheCustomerOfTheOrder =
          orders.stream()
            .filter(order -> order.isOpen())
            .anyMatch(order ->
              order.isLateForTheCustomerOfIt()
            )
            > limitFor(order.region()) && ready;
        return orders.pending().each(order -> {
            ship(order);
          })
          > limitFor(order.region());
        return orders.pending().each(order -> {
              ship(order);
            })
            > limitFor(order.region()) && ready;
        return orders.stream()
          .sorted() /* by date */
          .totalFor(
              order.customer(),
              order.region(),
              a
            )
            > limitFor(order.region()) && ready;
        return orders.stream()
          .sorted()
          // by date
          .totalFor(
              order.customer(),
              order.region(),
              a
            )
            > limitFor(order.region()) && ready;
        return orders.stream()
          .sorted()
          // by date
          .sum(a, b) > limitFor(order.region())
          && ready;
      }
    }
    ");
}

#[test]
fn an_operator_after_a_call_on_the_closing_brackets_line_stays_only_where_it_fits() {
    // A call after the brackets keeps the operator and its small right side
    // on their line only where they fit there; otherwise the operator takes
    // its own line and the brackets move in to line up with it, as they do
    // before an `&&` after an operator that stays on their line. After bare
    // brackets, a call's own included, the operator keeps its column either
    // way, so it stays, as it does where the line breaks after an
    // assignment's operator and the operators do not indent.
    let source = "class A { void m() { \
                  return linesOf(order.customer(), order.region()).size() > limit; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX; \
                  return new Total(order.customer(), order.region()).value() > limitForTheRegionOfTheCustomer; \
                  return linesOf(order.customer(), order.region()).first() instanceof ShipmentOfTheCustomer; \
                  int y = linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX; \
                  shippableToTheRegionOfTheCustomerX = linesOf(order.customer(), order.region()).size() > limitForTheRegionX; \
                  return countOf(order.customer(), order.region()) > limitForTheRegionOf && isPaidByTheCustomerOfTheOrder; \
                  return countOf(order.customer(), order.region()) > limitForTheRegionOfTheOrderAndTheCustomer; \
                  return Totals.countOf(order.customer(), order.region()) > limitForTheRegionOfTheOrder; \
                  return (int) linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX; \
                  return -linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return linesOf(
          order.customer(),
          order.region()
        ).size() > limit;
        return linesOf(
            order.customer(),
            order.region()
          ).size()
          > limitForTheRegionOfTheCustomerX;
        return new Total(
            order.customer(),
            order.region()
          ).value()
          > limitForTheRegionOfTheCustomer;
        return linesOf(
            order.customer(),
            order.region()
          ).first()
          instanceof ShipmentOfTheCustomer;
        int y = linesOf(
            order.customer(),
            order.region()
          ).size()
          > limitForTheRegionOfTheCustomerX;
        shippableToTheRegionOfTheCustomerX =
          linesOf(
            order.customer(),
            order.region()
          ).size() > limitForTheRegionX;
        return countOf(
            order.customer(),
            order.region()
          ) > limitForTheRegionOf
          && isPaidByTheCustomerOfTheOrder;
        return countOf(
          order.customer(),
          order.region()
        ) > limitForTheRegionOfTheOrderAndTheCustomer;
        return Totals.countOf(
          order.customer(),
          order.region()
        ) > limitForTheRegionOfTheOrder;
        return (int) linesOf(
            order.customer(),
            order.region()
          ).size()
          > limitForTheRegionOfTheCustomerX;
        return -linesOf(
            order.customer(),
            order.region()
          ).size()
          > limitForTheRegionOfTheCustomerX;
      }
    }
    ");
}

#[test]
fn a_comment_after_a_prefix_operator_that_breaks_no_line_moves_no_closing_brackets() {
    // A comment that starts or ends a line and prints on the operator's line
    // breaks no line either.
    let source = "class A { void m() { \
                  return (int) /* c */ countOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); \
                  return (int) countOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); \
                  return (int /* c */) countOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); \
                  return (int)\n/* c */ countOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); \
                  return -/* c */ countOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); \
                  return - /* c */\ncountOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); \
                  return (int) /* c */ countOf(order.customer(), order.region(), order.total()) > limit; \
                  return (int) /* c */ orders.pending().reduce(order.customer(), order.region(), a) > limitFor(order.region()); \
                  return (Boolean) /* c */ isShippable(order.customer(), order.region()) ? ship(order) : hold(order); \
                  if (!/* c */ isShippable(order.customer(), order.region())) return ship(order); \
                  return (int\n/* c */)\n(x = countOf(order.customer(), order.region(), a)) > limitFor(order.region()); \
                  return (Boolean)\n/* c */\nisShippable(order.customer()) ? shipOrder(order) : hold(order); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return (int) /* c */ countOf(
            order.customer(),
            order.region(),
            order.total()
          )
          > limitFor(order.region());
        return (int) countOf(
            order.customer(),
            order.region(),
            order.total()
          )
          > limitFor(order.region());
        return (int /* c */) countOf(
            order.customer(),
            order.region(),
            order.total()
          )
          > limitFor(order.region());
        return (int) /* c */ countOf(
            order.customer(),
            order.region(),
            order.total()
          )
          > limitFor(order.region());
        return -/* c */ countOf(
            order.customer(),
            order.region(),
            order.total()
          )
          > limitFor(order.region());
        return -/* c */ countOf(
            order.customer(),
            order.region(),
            order.total()
          )
          > limitFor(order.region());
        return (int) /* c */ countOf(
          order.customer(),
          order.region(),
          order.total()
        ) > limit;
        return (int) /* c */ orders
          .pending()
          .reduce(
            order.customer(),
            order.region(),
            a
          )
          > limitFor(order.region());
        return (Boolean) /* c */ isShippable(
          order.customer(),
          order.region()
        ) ? ship(order) : hold(order);
        if (!/* c */ isShippable(
          order.customer(),
          order.region()
        )) return ship(order);
        return (int)
          /* c */
          (x = countOf(
            order.customer(),
            order.region(),
            a
          )) > limitFor(order.region());
        return (Boolean)
          /* c */
          isShippable(order.customer())
          ? shipOrder(order)
          : hold(order);
      }
    }
    ");
    // One that spans lines breaks its line.
    format_stable_with_options(
        "class A { void m() { \
         return (int) /* c\n d */\ncountOf(order.customer(), order.region(), order.total()) > limitFor(order.region()); } }",
        &options,
    );
}

#[test]
fn code_after_a_cast_chain_of_one_call_follows_its_closing_brackets_as_without_the_cast() {
    // The call stays on the brackets' line, and the code after it stays only
    // where it fits there. Where the line breaks after the cast's `)`, the
    // brackets indent past it already, and an operator that does not fit
    // after them takes its own line. A head that
    // fits stays flat, and the call's own brackets then stay where they are.
    let source = "class A { void m() { \
                  return (int) new Total(order.customer(), order.region()).value() > limitForTheRegionOfTheCustomer; \
                  return -(int) new Total(order.customer(), order.region()).value() > limitForTheRegionOfTheCustomer; \
                  return (int) new Total(order.customer(), order.region()).value() > limit; \
                  return (Total) new Total(order.customer(), order.region()).value(order.x(), order.y()) ? SHIP : HOLD; \
                  return (Boolean) new Total(order.customer(), order.region()).value(order.x(), order.y()) && readyNow; \
                  return (int) new Total(order.customer(), order.region()).value() > limitForTheRegionOfTheCustomer ? SHIP : HOLD; \
                  return (CustomerOfTheOrderInTheRegion) new TotalOf(order.customer(), order.region()).value() > limit; \
                  return (CustomerOfTheOrderInTheRegion) new TotalOf(order.customer(), order.region()).value() > limitForTheRegionOfTheOrder; \
                  return (CustomerOfTheOrderInTheRegion) new TotalOf(order.customer(), order.region()).value() > limit ? SHIP : HOLD; \
                  return (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region()).size() > limit; \
                  return (int) new Total(x, y).value(order.customer(), order.region(), order.zed()) > limit; \
                  return (Total) new Total(x, y).value(order.customer(), order.region(), order.zed()) ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return (int) new Total(
            order.customer(),
            order.region()
          ).value()
          > limitForTheRegionOfTheCustomer;
        return -(int) new Total(
            order.customer(),
            order.region()
          ).value()
          > limitForTheRegionOfTheCustomer;
        return (int) new Total(
          order.customer(),
          order.region()
        ).value() > limit;
        return (Total) new Total(
            order.customer(),
            order.region()
          ).value(order.x(), order.y())
          ? SHIP
          : HOLD;
        return (Boolean) new Total(
            order.customer(),
            order.region()
          ).value(order.x(), order.y())
          && readyNow;
        return (int) new Total(
              order.customer(),
              order.region()
            ).value()
            > limitForTheRegionOfTheCustomer
          ? SHIP
          : HOLD;
        return (CustomerOfTheOrderInTheRegion)
          new TotalOf(
            order.customer(),
            order.region()
          ).value() > limit;
        return (CustomerOfTheOrderInTheRegion)
          new TotalOf(
            order.customer(),
            order.region()
          ).value()
          > limitForTheRegionOfTheOrder;
        return (CustomerOfTheOrderInTheRegion)
          new TotalOf(
            order.customer(),
            order.region()
          ).value() > limit ? SHIP : HOLD;
        return (CustomerOfTheOrderInTheRegion)
          linesOf(
            order.customer(),
            order.region()
          ).size() > limit;
        return (int) new Total(x, y).value(
          order.customer(),
          order.region(),
          order.zed()
        ) > limit;
        return (Total) new Total(x, y).value(
          order.customer(),
          order.region(),
          order.zed()
        ) ? SHIP : HOLD;
      }
    }
    ");
}

#[test]
fn a_chain_or_call_behind_a_cast_lines_up_with_the_code_after_it() {
    // A call on its own line lines up with the operator or `?` after it, as
    // without the cast. Where the line breaks after the cast's `)`, the
    // brackets move in past it to line up with an operator that indents
    // further. Where an operator can stay on their line, they move in only as
    // far as the operators around it.
    let source = "class A { void m() { \
                  return (int) new Total(order.customer(), order.region()).valueOfTheOrderInTheRegionOfTheCust() ? SHIP : HOLD; \
                  return (int) new Total(order.customer(), order.region()).valueOfTheOrderInTheRegionOfTheCust() && order.isPaidByThe(customer.a()); \
                  return (int) new Total(order.customer(), order.region()).valueOfTheOrderInTheRegionOfTheCust() > limit; \
                  return (int) linesOf(x).valueOfTheOrderInTheRegionOfTheCust() > limit; \
                  ship(order, (ShippablePolicyHolders) linesOf(x).value() > limit); \
                  return (ShippableOrderPolicyHolders) countOf(order.customer(), order.region()) > limitFor(order.region()) && ready; \
                  return (ShippableOrderPolicyHolders) o.countOf(order.customer(), order.region()) > limitFor(order.region()) && ready; \
                  return (ShippableOrderPolicyHolders) linesOf(order.customer(), order.region()).size() > limitFor(order.region()) && ready; \
                  return (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region()).size() > limit && isReady(order.customer()); \
                  return (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region()).size() > limit && isReady(order.customer()) || isDone(order.customer()); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return (int) new Total(
            order.customer(),
            order.region()
          )
          .valueOfTheOrderInTheRegionOfTheCust()
          ? SHIP
          : HOLD;
        return (int) new Total(
            order.customer(),
            order.region()
          )
          .valueOfTheOrderInTheRegionOfTheCust()
          && order.isPaidByThe(customer.a());
        return (int) new Total(
            order.customer(),
            order.region()
          )
          .valueOfTheOrderInTheRegionOfTheCust()
          > limit;
        return (int) linesOf(x)
          .valueOfTheOrderInTheRegionOfTheCust()
          > limit;
        ship(
          order,
          (ShippablePolicyHolders) linesOf(x)
            .value() > limit
        );
        return (ShippableOrderPolicyHolders)
          countOf(
              order.customer(),
              order.region()
            )
            > limitFor(order.region()) && ready;
        return (ShippableOrderPolicyHolders)
          o.countOf(
              order.customer(),
              order.region()
            )
            > limitFor(order.region()) && ready;
        return (ShippableOrderPolicyHolders)
          linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitFor(order.region()) && ready;
        return (CustomerOfTheOrderInTheRegion)
          linesOf(
            order.customer(),
            order.region()
          ).size() > limit
          && isReady(order.customer());
        return (CustomerOfTheOrderInTheRegion)
          linesOf(
              order.customer(),
              order.region()
            ).size() > limit
            && isReady(order.customer())
          || isDone(order.customer());
      }
    }
    ");
}

#[test]
fn code_after_a_cast_that_breaks_follows_its_closing_brackets_as_without_the_break() {
    // Where the types break, the brackets move in only where the code after
    // them takes its own line. Where the line breaks after an outer cast's
    // `)`, the lines of an inner cast's operand indent past it already. An
    // assignment breaks after its operator before a cast in its value does,
    // which then breaks after its `)` before inside its types.
    let source = "class A { void m() { \
                  return (Map<CustomerOfTheOrder, RegionOfTheOrder>) new Total(order.customer(), order.region()) ? SHIP : HOLD; \
                  return (Map<CustomerOfTheOrder, RegionOfTheOrder>) new Total(order.customer(), order.region()) ? ship(order.customer()) : HOLD; \
                  return (Map<CustomerOfTheOrder, RegionOfTheOrder>) new Total(order.customer(), order.region()).value() == limit; \
                  return (Map<CustomerOfTheOrder, RegionOfTheOrder>) new Total(order.customer(), order.region()).value() == limitForTheRegionOfTheCustomer; \
                  return (Map<CustomerOfTheOrder, RegionOfTheOrder>) new Total(order.customer(), order.region()).value().next() == limit; \
                  return (Map<CustomerOfTheOrder, RegionOfTheOrder>) linesOf(x) ? SHIP : HOLD; \
                  return (CustomerOfTheOrderInTheRegion) (int) new TotalOf(order.customer(), order.region()).value() > limit; \
                  return (CustomerOfTheOrderInTheRegion) (int) linesOf(order.customer(), order.region()) > limitFor(order.region()); \
                  return (CustomerOfTheOrderInTheRegion) (int) linesOf(order.customer(), order.region()).a(x).b(y).c(z) > limitFor(order.region()); \
                  return (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region()) ? SHIP : HOLD; \
                  return (CustomerOfTheOrderInTheRegion) linesOf(x).value() > limit; \
                  return (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region()).value() > limitForTheRegionOfTheOrder && ready(order.customer()); \
                  return (total = (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region())) > limitFor(order.region()); \
                  return (total = (CustomerOfTheOrderInTheRegion) linesOf(order.customer(), order.region())) ? SHIP : HOLD; \
                  return (total = (Map<Customer, RegionOfOrders>) linesOf(order.customer(), order.region())) > limitFor(order.region()); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return (Map<
          CustomerOfTheOrder,
          RegionOfTheOrder
        >) new Total(
          order.customer(),
          order.region()
        ) ? SHIP : HOLD;
        return (Map<
          CustomerOfTheOrder,
          RegionOfTheOrder
        >) new Total(
            order.customer(),
            order.region()
          )
          ? ship(order.customer())
          : HOLD;
        return (Map<
          CustomerOfTheOrder,
          RegionOfTheOrder
        >) new Total(
          order.customer(),
          order.region()
        ).value() == limit;
        return (Map<
          CustomerOfTheOrder,
          RegionOfTheOrder
        >) new Total(
            order.customer(),
            order.region()
          ).value()
          == limitForTheRegionOfTheCustomer;
        return (Map<
          CustomerOfTheOrder,
          RegionOfTheOrder
        >) new Total(
            order.customer(),
            order.region()
          )
          .value()
          .next() == limit;
        return (Map<
          CustomerOfTheOrder,
          RegionOfTheOrder
        >) linesOf(x)
          ? SHIP
          : HOLD;
        return (CustomerOfTheOrderInTheRegion)
          (int) new TotalOf(
            order.customer(),
            order.region()
          ).value() > limit;
        return (CustomerOfTheOrderInTheRegion)
          (int) linesOf(
            order.customer(),
            order.region()
          )
          > limitFor(order.region());
        return (CustomerOfTheOrderInTheRegion)
          (int) linesOf(
              order.customer(),
              order.region()
            )
            .a(x)
            .b(y)
            .c(z) > limitFor(order.region());
        return (CustomerOfTheOrderInTheRegion)
          linesOf(
            order.customer(),
            order.region()
          ) ? SHIP : HOLD;
        return (CustomerOfTheOrderInTheRegion)
          linesOf(x).value() > limit;
        return (CustomerOfTheOrderInTheRegion)
          linesOf(
              order.customer(),
              order.region()
            ).value()
            > limitForTheRegionOfTheOrder
          && ready(order.customer());
        return (total =
          (CustomerOfTheOrderInTheRegion)
            linesOf(
              order.customer(),
              order.region()
            ))
          > limitFor(order.region());
        return (total =
          (CustomerOfTheOrderInTheRegion)
            linesOf(
              order.customer(),
              order.region()
            )) ? SHIP : HOLD;
        return (total =
          (Map<Customer, RegionOfOrders>)
            linesOf(
              order.customer(),
              order.region()
            ))
          > limitFor(order.region());
      }
    }
    ");
}

#[test]
fn an_operator_after_a_call_on_moved_in_closing_brackets_stays_only_where_it_fits() {
    // Where a conditional or an operator after these operands takes its own
    // line and the brackets move in to line up with it, the operator after
    // the call stays on their line only where it fits there. Otherwise it
    // takes its own line, as the operators of these operands do, and the
    // brackets move in further to line up with it.
    let source = "class A { void m() { \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCusto ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustom ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).isEmpty() == limitForTheRegionOfTheCustomerX && ready; \
                  return -linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX && ready; \
                  return (int) linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX ? SHIP : HOLD; \
                  boolean b = linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX || ready; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustomerX
          ? SHIP
          : HOLD;
        return linesOf(
            order.customer(),
            order.region()
          ).size() > limitForTheRegionOfTheCusto
          ? SHIP
          : HOLD;
        return linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustom
          ? SHIP
          : HOLD;
        return linesOf(
              order.customer(),
              order.region()
            ).isEmpty()
            == limitForTheRegionOfTheCustomerX
          && ready;
        return -linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustomerX
          && ready;
        return (int) linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustomerX
          ? SHIP
          : HOLD;
        boolean b = linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustomerX
          || ready;
      }
    }
    ");
}

#[test]
fn an_operator_after_a_call_stays_only_where_it_fits_before_code_that_takes_its_own_line() {
    // The `?` or `&&` takes its own line in every layout, as a branch or its
    // right side is not small. The operator before it stays after the call
    // only where it fits, with the brackets lined up with the line after it.
    // So do the brackets of a chain's last call where its head stays flat.
    // Operands inside a chain's lambda do not line up with an operator after
    // the chain.
    let source = "class A { void m() { \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCusto ? ship(order.customer(), x) : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustom ? ship(order.customer(), x) : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCusto && isReady(order.customer(), x, y); \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustom && isReady(order.customer(), x, y); \
                  return new Total(order.customer(), order.region()).value(order.x(), order.y()) > limitForTheRegion && isReady(order.customer(), x, y); \
                  return (int) linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX && isReady(order.customer(), x, y); \
                  return linesOf(order.customer(), order.region()).size() > limit && ready ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOf && ready ? SHIP : HOLD; \
                  return linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX && ready ? SHIP : HOLD; \
                  return orders[order.index()].reduce(order.customer(), order.region()) > limit && isReady(order.customer(), x, y); \
                  return linesOf(order.customer()).at(order.region(), order.total()) > limit && ready ? ship(order.customer(), x) : HOLD; \
                  return orders.stream().filter(o -> linesOf(order.customer(), order.region()).size() > limitForTheRegionOfTheCustomerX).anyMatch(o -> o.isLate()) && isReady(order.customer(), x, y); \
                  return orders.stream().filter(o -> linesOf(order.customer(), order.region()).size() > limit).anyMatch(o -> o.isLate()) && isReady(order.customer(), x, y); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return linesOf(
            order.customer(),
            order.region()
          ).size() > limitForTheRegionOfTheCusto
          ? ship(order.customer(), x)
          : HOLD;
        return linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustom
          ? ship(order.customer(), x)
          : HOLD;
        return linesOf(
            order.customer(),
            order.region()
          ).size() > limitForTheRegionOfTheCusto
          && isReady(order.customer(), x, y);
        return linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustom
          && isReady(order.customer(), x, y);
        return new Total(
              order.customer(),
              order.region()
            ).value(order.x(), order.y())
            > limitForTheRegion
          && isReady(order.customer(), x, y);
        return (int) linesOf(
              order.customer(),
              order.region()
            ).size()
            > limitForTheRegionOfTheCustomerX
          && isReady(order.customer(), x, y);
        return linesOf(
            order.customer(),
            order.region()
          ).size() > limit && ready
          ? SHIP
          : HOLD;
        return linesOf(
              order.customer(),
              order.region()
            ).size() > limitForTheRegionOf
            && ready
          ? SHIP
          : HOLD;
        return linesOf(
                order.customer(),
                order.region()
              ).size()
              > limitForTheRegionOfTheCustomerX
            && ready
          ? SHIP
          : HOLD;
        return orders[order.index()].reduce(
            order.customer(),
            order.region()
          ) > limit
          && isReady(order.customer(), x, y);
        return linesOf(order.customer()).at(
            order.region(),
            order.total()
          ) > limit && ready
          ? ship(order.customer(), x)
          : HOLD;
        return orders.stream()
          .filter(
            o -> linesOf(
                order.customer(),
                order.region()
              ).size()
              > limitForTheRegionOfTheCustomerX
          )
          .anyMatch(o -> o.isLate())
          && isReady(order.customer(), x, y);
        return orders.stream()
          .filter(
            o -> linesOf(
              order.customer(),
              order.region()
            ).size() > limit
          )
          .anyMatch(o -> o.isLate())
          && isReady(order.customer(), x, y);
      }
    }
    ");
}

#[test]
fn code_after_a_chain_of_one_call_whose_head_ends_with_other_code_follows_its_closing_brackets() {
    // An array element, a name in parentheses, or an empty argument list
    // before the call leaves the code after the call's own closing brackets
    // where it is after a name. Where the operator takes its own line, so does
    // the conditional after it.
    let source = "class A { void m() { \
                  return orders[order.index()].reduce(order.customer(), order.region(), order.total()) > limit ? SHIP : HOLD; \
                  return orders[order.index()].reduce(order.customer(), order.region(), order.total()) > limit ? SHIP_IT_TO_THEM : HOLD_IT_BACK; \
                  return orders[order.index()].reduce(order.customer(), order.region(), order.total()) ? SHIP_IT_TO_THE_CUSTOMER : HOLD_IT_BACK; \
                  return orders[order.indexOfTheCustomerInTotal()].reduce(order.customer(), order.region()) > limit ? SHIP : HOLD; \
                  return (orders).reduce(order.customer(), order.region(), order.total()) > limit ? SHIP : HOLD; \
                  return new Total().reduce(order.customer(), order.region(), order.total()) > limit && ready ? SHIP : HOLD; \
                  return orders[order.index()].at(order.x()) > limit ? SHIP : HOLD; \
                  return orders[order.index()].size() > limitOfIt ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return orders[order.index()].reduce(
          order.customer(),
          order.region(),
          order.total()
        ) > limit ? SHIP : HOLD;
        return orders[order.index()].reduce(
            order.customer(),
            order.region(),
            order.total()
          ) > limit
          ? SHIP_IT_TO_THEM
          : HOLD_IT_BACK;
        return orders[order.index()].reduce(
            order.customer(),
            order.region(),
            order.total()
          )
          ? SHIP_IT_TO_THE_CUSTOMER
          : HOLD_IT_BACK;
        return orders[
          order.indexOfTheCustomerInTotal()
        ].reduce(
          order.customer(),
          order.region()
        ) > limit ? SHIP : HOLD;
        return (orders).reduce(
          order.customer(),
          order.region(),
          order.total()
        ) > limit ? SHIP : HOLD;
        return new Total().reduce(
            order.customer(),
            order.region(),
            order.total()
          ) > limit && ready
          ? SHIP
          : HOLD;
        return orders[order.index()].at(
          order.x()
        ) > limit ? SHIP : HOLD;
        return orders[
          order.index()
        ].size() > limitOfIt ? SHIP : HOLD;
      }
    }
    ");
}

#[test]
fn a_right_operand_after_closing_brackets_stays_whole_before_a_conditional() {
    // The conditional takes its own line rather than break the operand before
    // it.
    let source = "class A { void m() { \
                  return orders[a].at(order.xxxx(), order.y()) instanceof Total t ? SHIP : HOLD; \
                  return new Or(a).at(order.xxxx(), order.y()) == Or.sort(a, b) ? SHIP : HOLD; \
                  return orders.at(o -> { go(); }) instanceof Total t ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(34), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return orders[a].at(
            order.xxxx(),
            order.y()
          ) instanceof Total t
          ? SHIP
          : HOLD;
        return new Or(a).at(
            order.xxxx(),
            order.y()
          ) == Or.sort(a, b)
          ? SHIP
          : HOLD;
        return orders.at(o -> {
            go();
          }) instanceof Total t
          ? SHIP
          : HOLD;
      }
    }
    ");
}

#[test]
fn a_logical_operator_after_an_operator_on_its_own_line_stays_only_where_it_fits() {
    let source = "class A { void m() {
return totals.value(order.x()) == limitForTheRegion && ready;
return totals.value(order.x()) == limitForTheOrder && ready;
return totalOf(order.xx(), y) > limitForTheRegion || isOpen(order);
return totals.value(order.x()) == limitForTheRegion && ready ? SHIP : HOLD;
return totals.value(order.x()) instanceof TheTotal total && total.ready();
return totals.value(order.x()) instanceof LimitForTheRegion l && ready;
boolean late = totals.value(a) == limitForTheRegion && ready;
ship(totals.value(order.x()) == limitForTheRegion && ready);
} }";
    let options =
        Options { line_width: line_width(37), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return totals.value(order.x())
            == limitForTheRegion
          && ready;
        return totals.value(order.x())
            == limitForTheOrder && ready;
        return totalOf(order.xx(), y)
            > limitForTheRegion
          || isOpen(order);
        return totals.value(order.x())
              == limitForTheRegion
            && ready
          ? SHIP
          : HOLD;
        return totals.value(order.x())
            instanceof TheTotal total
          && total.ready();
        return totals.value(order.x())
            instanceof LimitForTheRegion
              l && ready;
        boolean late = totals.value(a)
            == limitForTheRegion
          && ready;
        ship(
          totals.value(order.x())
              == limitForTheRegion
            && ready
        );
      }
    }
    ");
}

#[test]
fn code_after_a_block_that_an_argument_ends_with_fits_after_all_of_its_closing_brackets() {
    let source = r#"class A { void m() {
return new Total(o -> { ship(o); }).value(order.xx(), order.yy()) ? SHIP : HOLD;
return Total.of(o -> { ship(o); }).value(order.xx(), order.yy()) ? SHIP : HOLD;
return new Total(o -> { ship(o); }).value(order.x()) && readyToday;
return linesOf(() -> { return a; }).size() > limitForEveryCustomer;
return new Or(a).at(new Total() { int x; }) instanceof Box t ? SHIP : HOLD;
return new Or(a).at(f(new A() { int x; })) instanceof Box t ? SHIP : HOLD;
return new Total("""
  a
  """).value(order.x()) ? SHIP : HOLD;
return new Total(new int[] { 1, 2, 3 }).value() > limitForEveryCustomer;
} }"#;
    let options =
        Options { line_width: line_width(37), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        return new Total(o -> {
          ship(o);
        }).value(
          order.xx(),
          order.yy()
        ) ? SHIP : HOLD;
        return Total.of(o -> {
          ship(o);
        }).value(
          order.xx(),
          order.yy()
        ) ? SHIP : HOLD;
        return new Total(o -> {
            ship(o);
          }).value(order.x())
          && readyToday;
        return linesOf(() -> {
            return a;
          }).size()
          > limitForEveryCustomer;
        return new Or(a).at(new Total() {
            int x;
          }) instanceof Box t
          ? SHIP
          : HOLD;
        return new Or(a).at(f(new A() {
            int x;
          })) instanceof Box t
          ? SHIP
          : HOLD;
        return new Total("""
          a
          """).value(order.x())
          ? SHIP
          : HOLD;
        return new Total(
            new int[] {1, 2, 3}
          ).value()
          > limitForEveryCustomer;
      }
    }
    "#);
}

#[test]
fn a_line_comment_in_a_conditional_after_a_call_breaks_before_both_operators() {
    let source = "class A { void m() {\n\
                  return ready ? SHIP // c\n: HOLD;\n\
                  return isShippable(order.customer()) ? SHIP // c\n: HOLD;\n\
                  return orders.at(order.x()) ? SHIP :\n// c\nHOLD;\n\
                  return orders[order.index()].at(order.x()) > limit ? SHIP // c\n: HOLD;\n\
                  submit(true, isShippable(order.customer()) ? SHIP // c\n: HOLD); } }";
    assert_snapshot!(format_stable(source), @"
    class A {
      void m() {
        return ready
          ? SHIP // c
          : HOLD;
        return isShippable(order.customer())
          ? SHIP // c
          : HOLD;
        return orders.at(order.x())
          ? SHIP
          // c
          : HOLD;
        return orders[order.index()].at(order.x()) > limit
          ? SHIP // c
          : HOLD;
        submit(
          true,
          isShippable(order.customer())
            ? SHIP // c
            : HOLD
        );
      }
    }
    ");
}

#[test]
fn a_comment_in_a_type_pattern_after_a_block_lambda_settles_in_one_pass() {
    let source = "class A { void m() { \
                  return new Or().any(o -> { return o; }) instanceof Total /* c */t ? SHIP : HOLD; } }";
    let options =
        Options { line_width: line_width(32), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void m() {
        return new Or().any(o -> {
              return o;
            })
            instanceof Total
              /* c */ t
          ? SHIP
          : HOLD;
      }
    }
    ");
}

#[test]
fn an_unbraced_body_follows_the_closing_brackets_of_a_binary_condition() {
    let source = "class A { void m() { \
                  if (ready && isShippable(order.customer(), order.region())) return ship(order); \
                  while (ready && isShippable(order.customer(), order.region())) step(); \
                  if (ready && isShippable(order.customer())) return ship(order); \
                  if (run(() -> { if (ready && isShippable(order.customer(), order.region())) return; }) && isShippable(order.customer(), order.region())) return ship(order); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if (ready
            && isShippable(
              order.customer(),
              order.region()
            )) return ship(order);
        while (ready
            && isShippable(
              order.customer(),
              order.region()
            )) step();
        if (ready
            && isShippable(order.customer()))
          return ship(order);
        if (run(() -> {
              if (ready
                  && isShippable(
                    order.customer(),
                    order.region()
                  )) return;
            })
            && isShippable(
              order.customer(),
              order.region()
            )) return ship(order);
      }
    }
    ");
}

#[test]
fn closing_brackets_that_end_a_chain_head_in_a_header_move_in_by_its_indent() {
    let source = "class A { void m() { \
                  if (findDeclaredMethod(enumType, \"valueOf\").getReturnType().isStatic()) { register(enumType); } \
                  while (new String[] {\"northern\", \"southern\"}.clone().toString().isBlank()) { register(enumType); } } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        if (findDeclaredMethod(
              enumType,
              "valueOf"
            )
            .getReturnType()
            .isStatic()) {
          register(enumType);
        }
        while (new String[] {
              "northern",
              "southern",
            }
            .clone()
            .toString()
            .isBlank()) {
          register(enumType);
        }
      }
    }
    "#);
}

#[test]
fn a_short_receiver_keeps_the_first_call_of_its_chain() {
    // The design's example at a width of 40 past the method body's indent.
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    let examples = ["class A {
  void m() {
    totals.add(
      o.lines()
        .filter(line -> line.isOpen())
        .count()
    );
  }
}
"];
    assert_examples_print_as_shown(&examples, &options);
}

#[test]
fn a_short_type_keeps_the_method_name_after_it() {
    // The design's examples at a width of 40 past the class body's indent.
    let options =
        Options { line_width: line_width(42), indent_width: indent_width(2), ..Options::default() };
    let examples = ["class A {
  @Test
  void shouldRejectAnOrderWithoutACustomer() {}

  @Test
  public void
      shouldRejectAnOrderWithoutLines() {}
}
"];
    assert_examples_print_as_shown(&examples, &options);
}

#[test]
fn a_short_type_no_wider_than_the_name_indent_keeps_the_name() {
    // `int` and `T` are no wider than the moved name's indent. `double` is
    // wider, and the comment and modifiers leave more than the type on its
    // line.
    let source = "class A { int shouldRejectAnOrderWithoutTheLines() {} \
                  T shouldRejectAnOrderWithoutTheLines() {} \
                  T rejectsAnOrder(Order order, Region region) {} \
                  double shouldRejectAnOrderWithoutLines() {} \
                  void /* c */ shouldRejectAnOrderWithoutLines() {} \
                  static <T> void shouldRejectAnOrderWithoutTheLines() {} \
                  @interface B { long shouldRejectAnOrderWithoutLine(); \
                  int shouldRejectAnOrderWithoutLine() default 1; } }";
    let options =
        Options { line_width: line_width(40), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      int shouldRejectAnOrderWithoutTheLines() {}

      T shouldRejectAnOrderWithoutTheLines() {}

      T rejectsAnOrder(
        Order order,
        Region region
      ) {}

      double
          shouldRejectAnOrderWithoutLines() {}

      void
          /* c */ shouldRejectAnOrderWithoutLines() {}

      static <T>
          void shouldRejectAnOrderWithoutTheLines() {}

      @interface B {
        long shouldRejectAnOrderWithoutLine();

        int shouldRejectAnOrderWithoutLine()
            default 1;
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_short_type_keeps_a_variable_name_no_wider_than_one_indent() {
    // With a 4-column indent, `int`, `long` and `T` are no wider than a moved
    // variable's indent, also where the parentheses of a `for` or a record
    // pattern break before it.
    let source = "class A { int exceptionallyLongOrdinaryFieldNameX; \
                  @Inject\nlong exceptionallyLongOrdinaryFieldNameX; \
                  @Inject long exceptionallyLongOrdinaryFieldNameX; \
                  final int exceptionallyLongOrdinaryFieldNameX; \
                  int exceptionallyLongOrdinaryFieldNameX = 1; \
                  int exceptionallyLongOrdinaryFieldNameX = compute(); \
                  int exceptionallyLongOrdinaryFieldNameX, secondFieldName; \
                  T exceptionallyLongOrdinaryFieldNameXY; \
                  record R(int exceptionallyLongOrdinaryComponentX, int b) {} \
                  void m(int exceptionallyLongOrdinaryParameterNam, \
                  final int exceptionallyLongOrdinaryParameterNam, \
                  int... exceptionallyLongOrdinaryParameterNam) { \
                  int exceptionallyLongOrdinaryLocalNameXY; \
                  for (int exceptionallyLongOrdinaryLocalNameX; ; ) {} \
                  if (o instanceof P(int exceptionallyLongOrdinaryComponentN)) {} } }";
    let options =
        Options { line_width: line_width(40), indent_width: indent_width(4), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
        int exceptionallyLongOrdinaryFieldNameX;
        @Inject
        long exceptionallyLongOrdinaryFieldNameX;
        @Inject
        long exceptionallyLongOrdinaryFieldNameX;
        final int
            exceptionallyLongOrdinaryFieldNameX;
        int exceptionallyLongOrdinaryFieldNameX =
            1;
        int exceptionallyLongOrdinaryFieldNameX =
            compute();
        int exceptionallyLongOrdinaryFieldNameX,
            secondFieldName;
        T exceptionallyLongOrdinaryFieldNameXY;

        record R(
            int exceptionallyLongOrdinaryComponentX,
            int b
        ) {}

        void m(
            int exceptionallyLongOrdinaryParameterNam,
            final int
                exceptionallyLongOrdinaryParameterNam,
            int...
                exceptionallyLongOrdinaryParameterNam
        ) {
            int exceptionallyLongOrdinaryLocalNameXY;
            for (
                int exceptionallyLongOrdinaryLocalNameX;
                ;
            ) {}
            if (o
                    instanceof P(
                        int exceptionallyLongOrdinaryComponentN
                    )) {}
        }
    }
    ");
}

#[test]
fn a_short_reference_type_keeps_the_name_after_it() {
    // A field's name is indented two columns past its type, and a method's
    // four. `public` and a comment inside the type leave more than the type
    // on its line.
    let source = "class Holder<T> { T exceptionallyLongFieldName; \
                  public T exceptionallyLongFieldName; \
                  Map exceptionallyLongFieldName; \
                  T exceptionallyLongMethodName() {} \
                  Map exceptionallyLongMethodNam() {} \
                  T[] exceptionallyLongMethodNam() {} \
                  a.B exceptionallyLongMethodNam() {} \
                  F<T> exceptionallyLongMethodNa() {} \
                  F<?> exceptionallyLongMethodNa() {} \
                  F</* c */ T> exceptionallyLongMethodN() {} \
                  F<A> [] exceptionallyLongMethod() {} \
                  Items exceptionallyLongMethodN() {} \
                  <U> F<U> exceptionallyLongMethod() {} \
                  @interface E { a.B exceptionallyLongElementN(); } \
                  record R(F<T> exceptionallyLongComponent) {} \
                  void m(T exceptionallyLongParameterName) { \
                  a.B exceptionallyLongLocalNam; } }";
    let options =
        Options { line_width: line_width(28), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class Holder<T> {
      T exceptionallyLongFieldName;
      public T
        exceptionallyLongFieldName;
      Map
        exceptionallyLongFieldName;

      T exceptionallyLongMethodName() {}

      Map exceptionallyLongMethodNam() {}

      T[] exceptionallyLongMethodNam() {}

      a.B exceptionallyLongMethodNam() {}

      F<T> exceptionallyLongMethodNa() {}

      F<?> exceptionallyLongMethodNa() {}

      F</* c */ T>
          exceptionallyLongMethodN() {}

      F<A>[]
          exceptionallyLongMethod() {}

      Items
          exceptionallyLongMethodN() {}

      <U>
          F<U> exceptionallyLongMethod() {}

      @interface E {
        a.B exceptionallyLongElementN();
      }

      record R(
        F<T>
          exceptionallyLongComponent
      ) {}

      void m(
        T exceptionallyLongParameterName
      ) {
        a.B
          exceptionallyLongLocalNam;
      }
    }
    ");
    check_contract_at_widths_and_modes(source);

    // A method's name is indented 16 columns past its type here.
    let source = "class A { F<? super T> exceptionallyLongName() {} \
                  F<? extends T> exceptionallyLongName() {} \
                  Map<? super K, V> exceptionallyLongName() {} }";
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(8), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
            F<? super T> exceptionallyLongName() {}

            F<? extends T> exceptionallyLongName() {}

            Map<? super K, V>
                            exceptionallyLongName() {}
    }
    ");
}

#[test]
fn arguments_after_a_short_name_move_in_where_its_chain_starts_below_the_arrow() {
    let source = "class C { void f() { \
                  run(openLinesForTheRegionCustomers -> ab.supplyAsyncForTheOrdersOf(() -> { return compute(); }, executor).thenApply(value -> value + 1).join()); \
                  run(lines -> ab.supplyAsyncForTheOrdersOf(() -> { return compute(); }, executor).thenApply(value -> value + 1).join()); } }";
    let options =
        Options { line_width: line_width(40), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        run(
          openLinesForTheRegionCustomers ->
            ab.supplyAsyncForTheOrdersOf(
                () -> {
                  return compute();
                },
                executor
              )
              .thenApply(value -> value + 1)
              .join()
        );
        run(
          lines -> ab
            .supplyAsyncForTheOrdersOf(
              () -> {
                return compute();
              },
              executor
            )
            .thenApply(value -> value + 1)
            .join()
        );
      }
    }
    ");
}

#[test]
fn a_short_name_keeps_its_first_call_where_its_chain_starts_a_line() {
    let source = "class C { Object f() { \
                  totals = orders.map(ab -> ab.lines().filter(line -> line.isOpen()).count()); \
                  totals = orders.map(abcd -> abcd.lines().filter(line -> line.isOpen()).count()); \
                  record(ab.lines().filter(line -> line.isOpen()).count(), orderCountForTheRegion); \
                  new Summary(ab.lines().filter(line -> line.isOpen()).count(), orderCountForRegion); \
                  Object[] all = { ab.lines().filter(line -> line.isOpen()).count(), orderCountForRegion }; \
                  record(ab.lines().filter(line -> line.isOpen()).count() + orderCountForTheRegion); \
                  record(ab.lines().filter(line -> line.isOpen()).isEmpty() ? firstOrderCount : orderCount); \
                  record(orderCountForTheRegion + ab.lines().filter(line -> line.isOpen()).count()); \
                  totals = orders.map(ab -> ab // lines\n.lines().filter(line -> line.isOpen()).count()); \
                  switch (kind) { case OPEN -> ab.lines().filter(line -> line.isOpen()).forEach(line -> line.ship()); default -> {} } \
                  totals = ab.lines().filter(line -> line.isOpen()).filter(line -> line.isShipped()).count(); \
                  return ab.lines().filter(line -> line.isOpen()).filter(line -> line.isShipped()).count(); \
                  totals = orders.map(openLinesOfTheOrdersShippedToTheCustomerInTheRegion -> ab.lines().filter(line -> line.isOpen()).count()); \
                  totals = orders.map(ab -> ab.lines().filter(line -> line.isOpen()).count() + orderCountForTheRegion); \
                  openLineTotalsForTheRegionTheCustomerAndTheShippings = ab.lines().filter(line -> line.isOpen()).count(); \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShipping : ab.lines().filter(line -> line.isOpen()).toList()) {} \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShipping : ab.lines().filter(line -> line.isOpen()).isEmpty() ? firstLines : lines) {} \
                  for (var line : ab.lines().filter(line -> line.isOpen()).filter(line -> line.isShipped()).toList()) {} \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShipp : /* c */ ab.lines().filter(line -> line.isOpen()).toList()) {} \
                  totals = // all\n ab.lines().filter(line -> line.isOpen()).count(); \
                  totals = // all\n ab.lines().filter(line -> line.isOpen()).count() + orderCountForTheRegion; \
                  totals = orders.map(x -> // all\n ab.lines().filter(line -> line.isOpen()).count()); \
                  for (var x : // c\n ab.lines().filter(line -> line.isOpen()).toList()) {} } }";
    let options =
        Options { line_width: line_width(60), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      Object f() {
        totals = orders.map(
          ab -> ab
            .lines()
            .filter(line -> line.isOpen())
            .count()
        );
        totals = orders.map(
          abcd -> abcd
            .lines()
            .filter(line -> line.isOpen())
            .count()
        );
        record(
          ab.lines()
            .filter(line -> line.isOpen())
            .count(),
          orderCountForTheRegion
        );
        new Summary(
          ab.lines()
            .filter(line -> line.isOpen())
            .count(),
          orderCountForRegion
        );
        Object[] all = {
          ab.lines()
            .filter(line -> line.isOpen())
            .count(),
          orderCountForRegion,
        };
        record(
          ab.lines()
            .filter(line -> line.isOpen())
            .count() + orderCountForTheRegion
        );
        record(
          ab.lines()
            .filter(line -> line.isOpen())
            .isEmpty()
            ? firstOrderCount
            : orderCount
        );
        record(
          orderCountForTheRegion
            + ab
              .lines()
              .filter(line -> line.isOpen())
              .count()
        );
        totals = orders.map(
          ab -> ab // lines
            .lines()
            .filter(line -> line.isOpen())
            .count()
        );
        switch (kind) {
          case OPEN -> ab
            .lines()
            .filter(line -> line.isOpen())
            .forEach(line -> line.ship());
          default -> {}
        }
        totals = ab
          .lines()
          .filter(line -> line.isOpen())
          .filter(line -> line.isShipped())
          .count();
        return ab
          .lines()
          .filter(line -> line.isOpen())
          .filter(line -> line.isShipped())
          .count();
        totals = orders.map(
          openLinesOfTheOrdersShippedToTheCustomerInTheRegion ->
            ab.lines()
              .filter(line -> line.isOpen())
              .count()
        );
        totals = orders.map(
          ab -> ab
            .lines()
            .filter(line -> line.isOpen())
            .count() + orderCountForTheRegion
        );
        openLineTotalsForTheRegionTheCustomerAndTheShippings =
          ab.lines()
            .filter(line -> line.isOpen())
            .count();
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShipping :
            ab.lines()
                .filter(line -> line.isOpen())
                .toList()) {}
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShipping :
            ab.lines()
                  .filter(line -> line.isOpen())
                  .isEmpty()
                ? firstLines
                : lines) {}
        for (var line : ab
            .lines()
            .filter(line -> line.isOpen())
            .filter(line -> line.isShipped())
            .toList()) {}
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShipp :
            /* c */ ab.lines()
                .filter(line -> line.isOpen())
                .toList()) {}
        totals = // all
          ab.lines()
            .filter(line -> line.isOpen())
            .count();
        totals = // all
          ab.lines()
            .filter(line -> line.isOpen())
            .count() + orderCountForTheRegion;
        totals = orders.map(x ->
          // all
          ab.lines()
            .filter(line -> line.isOpen())
            .count()
        );
        for (var x : // c
            ab.lines()
                .filter(line -> line.isOpen())
                .toList()) {}
      }
    }
    ");
    // A name as wide as a four-column indent keeps its first call.
    let source = "class C { void f() { \
                  totals = orders.map(abcd -> abcd.lines().filter(line -> line.isOpen()).count()); \
                  totals = orders.map(abcde -> abcde.lines().filter(line -> line.isOpen()).count()); } }";
    let options =
        Options { line_width: line_width(60), indent_width: indent_width(4), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
        void f() {
            totals = orders.map(
                abcd -> abcd
                    .lines()
                    .filter(line -> line.isOpen())
                    .count()
            );
            totals = orders.map(
                abcde -> abcde
                    .lines()
                    .filter(line -> line.isOpen())
                    .count()
            );
        }
    }
    ");
}

#[test]
fn a_short_name_in_an_enhanced_for_header_fits_the_indent_of_its_calls() {
    // The calls indent two indents past the receiver, as the header's wrapped
    // lines do, and three where the chain starts the test of a conditional.
    let source = "class C { void f() { \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShippin : rows.lines().filter(line -> line.isOpen()).toList()) {} \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShippin : items.lines().filter(line -> line.isOpen()).toList()) {} \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShippin : orders.lines().filter(line -> line.isOpen()).isEmpty() ? firstLines : lines) {} \
                  for (var lineOfTheOrderInTheRegionOfTheCustomerAndShippin : regions.lines().filter(line -> line.isOpen()).isEmpty() ? firstLines : lines) {} } }";
    let options =
        Options { line_width: line_width(60), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShippin :
            rows.lines()
                .filter(line -> line.isOpen())
                .toList()) {}
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShippin :
            items
                .lines()
                .filter(line -> line.isOpen())
                .toList()) {}
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShippin :
            orders.lines()
                  .filter(line -> line.isOpen())
                  .isEmpty()
                ? firstLines
                : lines) {}
        for (var
            lineOfTheOrderInTheRegionOfTheCustomerAndShippin :
            regions
                  .lines()
                  .filter(line -> line.isOpen())
                  .isEmpty()
                ? firstLines
                : lines) {}
      }
    }
    ");
    let source = "class C { void f() { \
                  for (var lineOfTheOrderInTheRegionOfTheCustomer : shipping.lines().filter(line -> line.isOpen()).toList()) {} \
                  for (var lineOfTheOrderInTheRegionOfTheCustomer : shippings.lines().filter(line -> line.isOpen()).toList()) {} } }";
    let options =
        Options { line_width: line_width(60), indent_width: indent_width(4), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
        void f() {
            for (var lineOfTheOrderInTheRegionOfTheCustomer :
                    shipping.lines()
                            .filter(line -> line.isOpen())
                            .toList()) {}
            for (var lineOfTheOrderInTheRegionOfTheCustomer :
                    shippings
                            .lines()
                            .filter(line -> line.isOpen())
                            .toList()) {}
        }
    }
    ");
}

#[test]
fn short_receivers_keep_the_first_call_of_a_broken_chain() {
    // The design's examples at a width of 40 past the method body's indent.
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    let examples = [r#"class A {
  void m() {
    totals.add(
      o.lines()
        .filter(line -> line.isOpen())
        .count()
    );
    labels.add(
      "".concat(order.customerName())
        .concat(order.region())
        .strip()
    );
    totals.add(
      $$$
        .lines()
        .filter(line -> line.isOpen())
        .count()
    );
    totals.add(
      $.lines()
        .filter(line -> line.isOpen())
        .count()
    );
    totals.add(
      \u0024
        .lines()
        .filter(line -> line.isOpen())
        .count()
    );
  }
}
"#];
    assert_examples_print_as_shown(&examples, &options);
}

#[test]
fn operators_join_after_closing_brackets_but_break_after_short_operands() {
    // The design's examples at a width of 40 past the method body's indent.
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    let examples = [r#"class A {
  void m() {
    return isShippable(
      order.customer(),
      order.region()
    ) ? ship(order) : hold(order);
    throw new IllegalStateException(
      id
        + " is not a supported "
        + "shipping method for "
        + region()
    );
    log.warn(
      id
        + " is not a supported carrier now!"
        + region()
    );
    query(
      ""
        + "SELECT total "
        + "FROM orders "
        + "WHERE region = "
        + region
    );
  }
}
"#];
    assert_examples_print_as_shown(&examples, &options);
}

#[test]
fn an_unbraced_loop_body_follows_the_closing_brackets_of_its_header() {
    let source = "class A { void m() { \
                  while (isShippable(order.customer(), order.region())) ship(order); \
                  for (int i = 0; isShippable(order.customer(), i); i++) ship(order); \
                  for (Order order : ordersFor(customer.region(), today, carrier)) ship(order); \
                  while (customerIsShippableForTheRegionOfTheOrder) ship(order); \
                  while (customerIsShippable && regionIsShippable) ship(order); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        while (isShippable(
          order.customer(),
          order.region()
        )) ship(order);
        for (
          int i = 0;
          isShippable(order.customer(), i);
          i++
        ) ship(order);
        for (Order order : ordersFor(
          customer.region(),
          today,
          carrier
        )) ship(order);
        while (
          customerIsShippableForTheRegionOfTheOrder
        ) ship(order);
        while (customerIsShippable
            && regionIsShippable)
          ship(order);
      }
    }
    ");
}

#[test]
fn an_unbraced_body_follows_the_closing_brackets_of_an_enhanced_for() {
    let source = "class A { void m() { \
                  for (Order order : customer.region().ordersFor(today, carrier)) ship(order); \
                  for (Order order : (List<Order>) ordersFor(customer.region(), today, carrier)) ship(order); \
                  for (final Map<Customer, List<Invoice>> invoices : invoicesFor(customer.region(), today)) send(invoices); \
                  for (String region : new String[] {\"north\", \"east\", \"south\", \"west\"}) ship(region); \
                  for (String region : new String[] {\"north\", \"east\", \"south\", \"west\"}.clone()) ship(region); \
                  for (Order order :\n// ready\nordersFor(customer)) ship(order); \
                  for (Order order :\n// ready\nordersFor(customer.region(), today, carrier)) ship(order); \
                  for (Order order : ordersFor(customer.region(), today) /* ready */) ship(order); \
                  for (Order order : ordersFor(customer.region(), today, carrier) /* ready */) ship(order); \
                  for (String region : new String[] // ready\n {north, east}) ship(region); \
                  for (// ready\nOrder order : ordersFor(customer.region(), today, carrier)) ship(order); \
                  for (Order order : ordersForTheRegionOfTheCustomer) ship(order); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        for (Order order : customer
            .region()
            .ordersFor(today, carrier))
          ship(order);
        for (Order order :
            (List<Order>) ordersFor(
              customer.region(),
              today,
              carrier
            )) ship(order);
        for (final Map<Customer, List<Invoice>>
            invoices : invoicesFor(
              customer.region(),
              today
            )) send(invoices);
        for (String region : new String[] {
          "north",
          "east",
          "south",
          "west",
        }) ship(region);
        for (String region : new String[] {
          "north",
          "east",
          "south",
          "west",
        }.clone()) ship(region);
        for (Order order :
            // ready
            ordersFor(customer))
          ship(order);
        for (Order order :
            // ready
            ordersFor(
              customer.region(),
              today,
              carrier
            )) ship(order);
        for (Order order : ordersFor(
          customer.region(),
          today
        ) /* ready */)
          ship(order);
        for (Order order : ordersFor(
          customer.region(),
          today,
          carrier
        ) /* ready */)
          ship(order);
        for (String region :
            new String[] // ready
              {north, east})
          ship(region);
        for ( // ready
          Order order : ordersFor(
            customer.region(),
            today,
            carrier
          )
        ) ship(order);
        for (Order order :
            ordersForTheRegionOfTheCustomer)
          ship(order);
      }
    }
    "#);
    check_contract_at_widths_and_modes(source);
}

#[test]
fn an_unbraced_body_after_closing_brackets_breaks_on_their_line() {
    let source = "class A { void m() { \
                  if (isShippable(order.customer(), order.region())) return shipTo(order, customer, region, today); \
                  if (isShippable(order.customer(), order.region())) return shipEverythingToTheCustomer; \
                  if (isShippable(order.customer(), order.region())) return ship(order); else hold(order); \
                  if (ready) if (isShippable(order.customer(), order.region())) ship(order); else hold(order); \
                  if (isShippable(order.customer(), order.region())) { return ship(order); } } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if (isShippable(
          order.customer(),
          order.region()
        )) return shipTo(
          order,
          customer,
          region,
          today
        );
        if (isShippable(
          order.customer(),
          order.region()
        )) return shipEverythingToTheCustomer;
        if (isShippable(
          order.customer(),
          order.region()
        )) return ship(order);
        else hold(order);
        if (ready)
          if (isShippable(
            order.customer(),
            order.region()
          )) ship(order);
          else hold(order);
        if (isShippable(
          order.customer(),
          order.region()
        )) {
          return ship(order);
        }
      }
    }
    ");
}

#[test]
fn only_comments_before_an_unbraced_body_keep_it_below_closing_brackets() {
    let source = "class A { void m() { \
                  if (isShippable(order.customer(), order.region())) // ready\n return ship(order); \
                  if (isShippable(order.customer(), order.region()))\n// ready\n return ship(order); \
                  if (isShippable(order.customer(), order.region())) /* ready */ return ship(order); \
                  if (isShippable(order.customer(), order.region()) /* ready */) return ship(order); \
                  if (isShippable(order.customer(), order.region())) return ship(order); // shipped\n \
                  if (isShippable(order.customer(), order.region())) return ship(order) /* shipped */; } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if (isShippable(
          order.customer(),
          order.region()
        ))
          // ready
          return ship(order);
        if (isShippable(
          order.customer(),
          order.region()
        ))
          // ready
          return ship(order);
        if (isShippable(
          order.customer(),
          order.region()
        ))
          /* ready */ return ship(order);
        if (isShippable(
          order.customer(),
          order.region()
        ) /* ready */)
          return ship(order);
        if (isShippable(
          order.customer(),
          order.region()
        )) return ship(order); // shipped
        if (isShippable(
          order.customer(),
          order.region()
        )) return ship(order); /* shipped */
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn an_unbraced_body_follows_a_closing_bracket_that_a_comment_puts_on_its_own_line() {
    let source = "class A { void m() { \
                  if ( // ready\nshippable) ship(order); else { hold(order); } \
                  while ( // ready\nshippable) ship(order); \
                  for ( // ready\nOrder order : orders) ship(order); \
                  for ( // ready\n;;) ship(order); \
                  if (\n// ready\nshippable) ship(order); \
                  if (shippable // ready\n) ship(order); else hold(order); \
                  if (shippable || paid // ready\n) ship(order); \
                  while (isShippable(order) // ready\n) ship(order); \
                  for (Order order : orders // ready\n) ship(order); \
                  if (shippable || paid\n/* ready */\n) ship(order); \
                  if (shippable || paid /* ready\n now */) ship(order); \
                  while (customerIsShippableForTheRegion /* ready */) ship(order); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if ( // ready
          shippable
        ) ship(order);
        else {
          hold(order);
        }
        while ( // ready
          shippable
        ) ship(order);
        for ( // ready
          Order order : orders
        ) ship(order);
        for ( // ready
          ;;
        ) ship(order);
        if (
          // ready
          shippable
        ) ship(order);
        if (
          shippable // ready
        ) ship(order);
        else hold(order);
        if (shippable || paid // ready
        ) ship(order);
        while (isShippable(order) // ready
        ) ship(order);
        for (Order order : orders // ready
        ) ship(order);
        if (shippable || paid
        /* ready */
        ) ship(order);
        if (shippable || paid /* ready
     now */)
          ship(order);
        while (
          customerIsShippableForTheRegion /* ready */
        ) ship(order);
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_comment_that_breaks_the_header_leaves_the_unbraced_body_below() {
    let source = "class A { void m() { \
                  if (\n// ready\nisShippable(order)) return ship(order); \
                  while (/* ready\n now */ isShippable(order)) ship(order); \
                  while (/* ready\n now */ isShippable(order.customer(), order.region())) ship(order); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if (
        // ready
        isShippable(order))
          return ship(order);
        while (/* ready
     now */ isShippable(order))
          ship(order);
        while (/* ready
     now */ isShippable(
          order.customer(),
          order.region()
        )) ship(order);
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn short_binary_operands_break_like_longer_operands() {
    let source = "class A { void m() { \
                  record(ab + \"is not a supported\" + \"shipping method\" + region()); \
                  record(abc + \"is not a supported\" + \"shipping method\" + region()); \
                  record(0 + firstOrderCountForRegion + secondOrderCountForRegion); \
                  record(ab + computeTotalFor(order.customer(), order.region()) + tax(order)); \
                  record(ab /* id */ + \"is not a supported\" + \"shipping method\" + region()); \
                  return ab + \"is not a supported\" + \"shipping method\" + region(); \
                  total = ab + \"is not a supported\" + \"shipping method\" + region(); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        record(
          ab
            + "is not a supported"
            + "shipping method"
            + region()
        );
        record(
          abc
            + "is not a supported"
            + "shipping method"
            + region()
        );
        record(
          0
            + firstOrderCountForRegion
            + secondOrderCountForRegion
        );
        record(
          ab
            + computeTotalFor(
              order.customer(),
              order.region()
            )
            + tax(order)
        );
        record(
          ab /* id */
            + "is not a supported"
            + "shipping method"
            + region()
        );
        return ab
          + "is not a supported"
          + "shipping method"
          + region();
        total = ab
          + "is not a supported"
          + "shipping method"
          + region();
      }
    }
    "#);
    // With an indent of four, a name of three characters keeps the operator,
    // and one of five does not.
    let source = "class A { void m() { \
                  record(abc + \"is not a supported\" + \"shipping method\" + region()); \
                  record(abcde + \"is not a supported\" + \"shipping method\" + region()); } }";
    let options =
        Options { line_width: line_width(48), indent_width: indent_width(4), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
        void m() {
            record(
                abc
                    + "is not a supported"
                    + "shipping method"
                    + region()
            );
            record(
                abcde
                    + "is not a supported"
                    + "shipping method"
                    + region()
            );
        }
    }
    "#);
}

#[test]
fn closing_brackets_that_start_a_line_keep_the_operator_after_them() {
    let source = "class A { void m() { \
                  record(computeTotalFor(order.customer(), order.region()) + shippingCostFor(order) + tax(order)); \
                  record(order.computeTotalFor(order.customer(), order.region()) + shippingCostFor(order) + tax(order)); \
                  record(computeTotalFor(order.customer(), order.region()) + shippingCostFor(order.customer(), order.region()) + tax(order)); \
                  record(new Total(order.customer(), order.region()) instanceof Shipped); \
                  record((isShippableNow(order) || isShippableLater(order)) && isPaid(order) && isPacked(order)); \
                  record(order.lines().filter(line -> line.isOpenAndShippable()).count() + shippingCostFor(order) + tax(order)); \
                  record(order.first(order.customer()).total(order.region()) + shippingCostFor(order) + tax(order)); \
                  record(computeTotalFor(order.customer(), order.region()) /* total */ + shippingCostFor(order) + tax(order)); \
                  record(computeTotalFor(order.customer(), order.region()) // total\n+ shippingCostFor(order) + tax(order)); \
                  total = computeTotalFor(order.customer(), order.region()) + shippingCostFor(order) + tax(order); \
                  return computeTotalFor(order.customer(), order.region()) + shippingCostFor(order) + tax(order); \
                  if (computeTotalFor(order.customer(), order.region()) + shippingCostFor(order) > limit) {} } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        record(
          computeTotalFor(
              order.customer(),
              order.region()
            )
            + shippingCostFor(order)
            + tax(order)
        );
        record(
          order.computeTotalFor(
              order.customer(),
              order.region()
            )
            + shippingCostFor(order)
            + tax(order)
        );
        record(
          computeTotalFor(
              order.customer(),
              order.region()
            )
            + shippingCostFor(
              order.customer(),
              order.region()
            )
            + tax(order)
        );
        record(
          new Total(
            order.customer(),
            order.region()
          ) instanceof Shipped
        );
        record(
          (isShippableNow(order)
              || isShippableLater(order))
            && isPaid(order)
            && isPacked(order)
        );
        record(
          order
            .lines()
            .filter(line ->
              line.isOpenAndShippable()
            )
            .count()
            + shippingCostFor(order)
            + tax(order)
        );
        record(
          order
            .first(order.customer())
            .total(order.region())
            + shippingCostFor(order)
            + tax(order)
        );
        record(
          computeTotalFor(
              order.customer(),
              order.region()
            ) /* total */
            + shippingCostFor(order)
            + tax(order)
        );
        record(
          computeTotalFor(
              order.customer(),
              order.region()
            ) // total
            + shippingCostFor(order)
            + tax(order)
        );
        total = computeTotalFor(
            order.customer(),
            order.region()
          )
          + shippingCostFor(order)
          + tax(order);
        return computeTotalFor(
            order.customer(),
            order.region()
          )
          + shippingCostFor(order)
          + tax(order);
        if (computeTotalFor(
                order.customer(),
                order.region()
              )
              + shippingCostFor(order)
            > limit) {}
      }
    }
    ");
}

#[test]
fn closing_brackets_that_start_a_line_keep_the_question_mark_after_them() {
    let source = "class A { void m() { \
                  record(isShippable(order.customer(), order.region()) ? ship(order) : hold(order)); \
                  record(order.isShippable(order.customer(), order.region()) ? ship(order) : hold(order)); \
                  var x = isShippable(order.customer(), order.region()) ? shipTheOrderTo(order.customer(), order.region()) : hold(order); \
                  var y = isShippable(order.customer(), order.region()) /* ready */ ? ship(order) : hold(order); \
                  var z = order.lines().filter(line -> line.isOpenAndShippable()).isEmpty() ? ship(order) : hold(order); \
                  if (isShippable(order.customer(), order.region()) ? ship(order) : hold(order)) {} } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        record(
          isShippable(
            order.customer(),
            order.region()
          ) ? ship(order) : hold(order)
        );
        record(
          order.isShippable(
            order.customer(),
            order.region()
          ) ? ship(order) : hold(order)
        );
        var x = isShippable(
            order.customer(),
            order.region()
          )
          ? shipTheOrderTo(
              order.customer(),
              order.region()
            )
          : hold(order);
        var y = isShippable(
            order.customer(),
            order.region()
          ) /* ready */
          ? ship(order)
          : hold(order);
        var z = order
          .lines()
          .filter(line ->
            line.isOpenAndShippable()
          )
          .isEmpty()
          ? ship(order)
          : hold(order);
        if (isShippable(
              order.customer(),
              order.region()
            )
            ? ship(order)
            : hold(order)) {}
      }
    }
    ");
}

#[test]
fn an_array_creations_closing_brace_keeps_the_code_after_it() {
    let source = "class A { void m() { \
                  key = new Object[] {customer.region(), order.region(), today}.hashCode() + suffix + region; \
                  ready = new Object[] {customer.region(), order.region(), today} == regions ? paid : open; \
                  ready = new Object[] {customer.region(), order.region(), today} == regions ? ship(order) : hold(order); \
                  ready = new Object[] // ready\n {customer.region(), today} == regions ? ship(order) : hold(order); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        key = new Object[] {
            customer.region(),
            order.region(),
            today,
          }.hashCode()
          + suffix
          + region;
        ready = new Object[] {
          customer.region(),
          order.region(),
          today,
        } == regions ? paid : open;
        ready = new Object[] {
            customer.region(),
            order.region(),
            today,
          } == regions
          ? ship(order)
          : hold(order);
        ready = new Object[] // ready
          {customer.region(), today} == regions
          ? ship(order)
          : hold(order);
      }
    }
    ");
}

#[test]
fn the_closing_bracket_of_an_array_access_keeps_the_code_after_it() {
    // An array that can break before the brackets instead, such as a field in
    // an initializer or an element of another array, or a comment before them
    // leaves the code after them as after a name.
    let source = "class A { void m() { \
                  return orders[order.indexOfTheCustomerAndTheRegion()] ? SHIP : HOLD; \
                  return orders[order.indexOfTheCustomerAndTheRegion()].isPositive().isEqualTo(expected); \
                  return orders[order.indexOfTheCustomerAndTheRegion()].size() > limitForTheRegionOfTheCustomer; \
                  if (orders[order.indexOfTheCustomerAndTheRegion()]) return x; \
                  if (this.shop.orders[order.index()].isShippable(customer)) return x; \
                  boolean theDeliverable = this.shop.orders[order.indexOfTheCustomer()] && inStock; \
                  return orders[order.indexOfTheCustomer()][order.region()] ? SHIP : HOLD; \
                  return orders // ready\n [order.indexOfTheCustomerAndTheRegion()] ? SHIP : HOLD; } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        return orders[
          order.indexOfTheCustomerAndTheRegion()
        ] ? SHIP : HOLD;
        return orders[
            order
              .indexOfTheCustomerAndTheRegion()
          ]
          .isPositive()
          .isEqualTo(expected);
        return orders[
            order
              .indexOfTheCustomerAndTheRegion()
          ].size()
          > limitForTheRegionOfTheCustomer;
        if (orders[
          order.indexOfTheCustomerAndTheRegion()
        ]) return x;
        if (this.shop.orders[
          order.index()
        ].isShippable(customer)) return x;
        boolean theDeliverable = this.shop
          .orders[order.indexOfTheCustomer()]
          && inStock;
        return orders[
          order.indexOfTheCustomer()
        ][order.region()]
          ? SHIP
          : HOLD;
        return orders // ready
          [
            order
              .indexOfTheCustomerAndTheRegion()
          ]
          ? SHIP
          : HOLD;
      }
    }
    ");
}

#[test]
fn closing_brackets_behind_a_prefix_operator_keep_the_code_after_them() {
    let source = "class A { void m() { \
                  if (!isShippable(order.customer(), order.region())) return ship(order); \
                  if (!isShippable(order.customer(), order.region())) continue; \
                  return !isShippable(order.customer(), order.region()) ? ship(order) : hold(order); \
                  return !(order.isPaidInFull() && order.isShippableTo(region)) ? ship(order) : hold(order); \
                  record(!isShippable(order.customer(), order.region()) && isPaid(order) && isPacked(order)); \
                  record(isPaid(order) && !isShippable(order.customer(), order.region()) && isPacked(order)); \
                  if (! // never\nisShippable(order.customer(), order.region())) return ship(order); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if (!isShippable(
          order.customer(),
          order.region()
        )) return ship(order);
        if (!isShippable(
          order.customer(),
          order.region()
        )) continue;
        return !isShippable(
          order.customer(),
          order.region()
        ) ? ship(order) : hold(order);
        return !(
          order.isPaidInFull()
          && order.isShippableTo(region)
        ) ? ship(order) : hold(order);
        record(
          !isShippable(
              order.customer(),
              order.region()
            )
            && isPaid(order)
            && isPacked(order)
        );
        record(
          isPaid(order)
            && !isShippable(
              order.customer(),
              order.region()
            )
            && isPacked(order)
        );
        if (! // never
            isShippable(
              order.customer(),
              order.region()
            ))
          return ship(order);
      }
    }
    ");
}

#[test]
fn closing_brackets_behind_a_cast_keep_the_code_after_them() {
    let source = "class A { void m() { \
                  if ((Boolean) isShippable(order.customer(), order.region())) return ship(order); \
                  if ((ShippableOrderPolicyHolderType) call(a)) return x; \
                  if (!(Boolean) isShippable(order.customer(), order.region())) continue; \
                  if (ready && (Boolean) isShippable(order.customer(), order.region())) return ship(order); \
                  if (ready && (ShippableOrderPolicyHolders) call(a)) return x; \
                  return (Boolean) isShippable(order.customer(), order.region()) ? ship(order) : hold(order); \
                  return (ShippableOrderPolicyHolders) call(a) ? ship(order) : hold(order); \
                  return (Boolean) isShippable(order.customer(), order.region()) ? shipTheOrder(order) : holdTheOrder(order); \
                  return (ShippableOrderPolicyHolders) call(a) ? shipTheOrder(order) : holdTheOrder(order); \
                  String state = (Boolean) ok(a) ? ship(o) : hold(o); \
                  record((Boolean) isShippable(order.customer(), order.region()) && isPaid(order) && isPacked(order)); \
                  record(isPaid(order) && (Boolean) isShippable(order.customer(), order.region()) && isPacked(order)); \
                  return (double) linesOf(order.customer(), order.region()) / (double) limitFor(order.region()); \
                  return (ShippableOrderPolicyHolders) call(a) / limitFor(order.region()); \
                  return (ShippableOrderPolicyHolders) callTheMethod(order.customer(), order.region()) / limitFor(order.region()); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        if ((Boolean) isShippable(
          order.customer(),
          order.region()
        )) return ship(order);
        if ((ShippableOrderPolicyHolderType)
            call(a))
          return x;
        if (!(Boolean) isShippable(
          order.customer(),
          order.region()
        )) continue;
        if (ready
            && (Boolean) isShippable(
              order.customer(),
              order.region()
            )) return ship(order);
        if (ready
            && (ShippableOrderPolicyHolders)
              call(a))
          return x;
        return (Boolean) isShippable(
          order.customer(),
          order.region()
        ) ? ship(order) : hold(order);
        return (ShippableOrderPolicyHolders)
          call(a)
          ? ship(order)
          : hold(order);
        return (Boolean) isShippable(
            order.customer(),
            order.region()
          )
          ? shipTheOrder(order)
          : holdTheOrder(order);
        return (ShippableOrderPolicyHolders)
          call(a)
          ? shipTheOrder(order)
          : holdTheOrder(order);
        String state =
          (Boolean) ok(a) ? ship(o) : hold(o);
        record(
          (Boolean) isShippable(
              order.customer(),
              order.region()
            )
            && isPaid(order)
            && isPacked(order)
        );
        record(
          isPaid(order)
            && (Boolean) isShippable(
              order.customer(),
              order.region()
            )
            && isPacked(order)
        );
        return (double) linesOf(
            order.customer(),
            order.region()
          )
          / (double) limitFor(order.region());
        return (ShippableOrderPolicyHolders)
          call(a) / limitFor(order.region());
        return (ShippableOrderPolicyHolders)
          callTheMethod(
            order.customer(),
            order.region()
          )
          / limitFor(order.region());
      }
    }
    ");
}

#[test]
fn closing_brackets_in_parentheses_keep_the_code_after_them() {
    let source = "class A { void m() { \
                  x = (findOrders(customerIdentifier, regionIdentifier)).stream().filter(o -> o.isOpen()).toList(); \
                  return (linesOf(order.customer(), order.region()).isEmpty()) == limits.forRegion(region).isOpen(); \
                  return !(linesOf(order.customer(), order.region()).isEmpty()) == limits.forRegion(region).isOpen(); \
                  return (orders.stream().filter(order -> order.isOpen()).anyMatch(order -> order.isLateForTheCustomerOfIt())) > limitFor(order.region()); \
                  return ((int) linesOf(order.customer(), order.region(), today)) > limitFor(order.region()); \
                  return (linesOf(order.customer(), order.region(), today)) > limit; \
                  return (isShippable(order.customer(), order.region())) ? ship(order) : hold(order); \
                  return ((isShippable(order.customer(), order.region()))) ? shipTheOrder(order) : holdTheOrder(order); \
                  if ((isShippable(order.customer(), order.region()))) return ship(order); \
                  if (ready && !(isShippable(order.customer(), order.region()))) return ship(order); \
                  if ((linesOf(order.customer(), order.region())).stream().allMatch(line -> line.isOpen())) return ship(order); \
                  if ((isShippable(order.customer(), order.region()) /* now */)) return ship(order); \
                  return (ordersOfTheLargestRegion.linesOf(order.customer(), order.region())) > limitFor(order.region()); \
                  return (linesOf(order.customer(), today).isEmpty()) == limitFor(order.day()); \
                  return ((ShippableOrderPolicy) policyForTheOrder(order.customer(), order.region())) == policyFor(order.region()); \
                  return (linesOf(order.customer(), order.region(), today) == null) && isPaid(order.region(), today); \
                  return (linesOf(order.customer(), order.region(), today) instanceof Lines) || isPaid(order, today); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        x = (findOrders(
            customerIdentifier,
            regionIdentifier
          ))
          .stream()
          .filter(o -> o.isOpen())
          .toList();
        return (linesOf(
            order.customer(),
            order.region()
          ).isEmpty())
          == limits.forRegion(region).isOpen();
        return !(linesOf(
            order.customer(),
            order.region()
          ).isEmpty())
          == limits.forRegion(region).isOpen();
        return (orders.stream()
          .filter(order -> order.isOpen())
          .anyMatch(order ->
            order.isLateForTheCustomerOfIt()
          ))
          > limitFor(order.region());
        return ((int) linesOf(
            order.customer(),
            order.region(),
            today
          ))
          > limitFor(order.region());
        return (linesOf(
          order.customer(),
          order.region(),
          today
        )) > limit;
        return (isShippable(
          order.customer(),
          order.region()
        )) ? ship(order) : hold(order);
        return ((isShippable(
            order.customer(),
            order.region()
          )))
          ? shipTheOrder(order)
          : holdTheOrder(order);
        if ((isShippable(
          order.customer(),
          order.region()
        ))) return ship(order);
        if (ready
            && !(isShippable(
              order.customer(),
              order.region()
            ))) return ship(order);
        if ((linesOf(
              order.customer(),
              order.region()
            ))
            .stream()
            .allMatch(line -> line.isOpen()))
          return ship(order);
        if ((isShippable(
          order.customer(),
          order.region()
        ) /* now */))
          return ship(order);
        return (ordersOfTheLargestRegion
          .linesOf(
            order.customer(),
            order.region()
          ))
          > limitFor(order.region());
        return (linesOf(order.customer(), today)
          .isEmpty()) == limitFor(order.day());
        return ((ShippableOrderPolicy)
          policyForTheOrder(
            order.customer(),
            order.region()
          ))
          == policyFor(order.region());
        return (linesOf(
            order.customer(),
            order.region(),
            today
          ) == null)
          && isPaid(order.region(), today);
        return (linesOf(
            order.customer(),
            order.region(),
            today
          ) instanceof Lines)
          || isPaid(order, today);
      }
    }
    ");
}

#[test]
fn closing_brackets_that_end_an_assignment_in_parentheses_move_in() {
    let source = "class A { void m() { \
                  ready = (paid = isPaidByTheCustomer(order.customer(), order.region(), today)) && (open = isShippable(order.customer(), order.region(), today)); \
                  x = (order = findOrder(customer, region, today)).stream().filter(o -> o.isOpen()).toList(); \
                  return (orders = linesOf(order.customer(), order.region(), today)) == limitFor(order.region()); \
                  return (x = linesOf(order.customer(), order.region(), today)) > limit; \
                  return (ready = isShippable(order.customer(), order.region(), today)) ? shipTheOrder(order) : holdTheOrder(order); \
                  return (ready = isShippable(order.customer(), order.region())) ? ship(order) : hold(order); \
                  return (total = (int) linesOf(order.customer(), order.region(), today)) > limitFor(order.region()); \
                  return (int) (total = linesOf(order.customer(), order.region(), today)) > limitFor(order.region()); \
                  return (x = new int[] { firstOrder, secondOrder, thirdOrder }) == limitFor(order.region(), today); \
                  if (!(ready = isShippable(order.customer(), order.region(), today))) return ship(order); \
                  if ((ready = isShippable(order.customer(), order.region(), today)) && isPaid(order.region())) return ship(order); \
                  if (ready || !(open = isShippable(order.customer(), order.region(), today))) return ship(order); \
                  while ((line = reader.nextLine(order.customer(), order.region())) != null) { read(line); } \
                  return (shippableOrder = linesOf(order.customer())) == limitFor(order.region()); \
                  return (x = linesOf(orders)) instanceof Order other && isPaid(other, order.region()); \
                  return (x = linesOf(order.customer(), order.region()).in(region, today)) > limit || ready && open; \
                  return (x = linesOf(order.customer(), order.region()).in(region, today)) > limit && ready; \
                  return (first = second = linesOf(order.customer(), order.region(), today)) == limitFor(order.region()); \
                  return (x = /* c */ linesOf(order.customer(), order.region(), today)) == limitFor(order.region()); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class A {
      void m() {
        ready = (paid = isPaidByTheCustomer(
            order.customer(),
            order.region(),
            today
          ))
          && (open = isShippable(
            order.customer(),
            order.region(),
            today
          ));
        x = (order = findOrder(
            customer,
            region,
            today
          ))
          .stream()
          .filter(o -> o.isOpen())
          .toList();
        return (orders = linesOf(
            order.customer(),
            order.region(),
            today
          ))
          == limitFor(order.region());
        return (x = linesOf(
          order.customer(),
          order.region(),
          today
        )) > limit;
        return (ready = isShippable(
            order.customer(),
            order.region(),
            today
          ))
          ? shipTheOrder(order)
          : holdTheOrder(order);
        return (ready = isShippable(
          order.customer(),
          order.region()
        )) ? ship(order) : hold(order);
        return (total = (int) linesOf(
            order.customer(),
            order.region(),
            today
          ))
          > limitFor(order.region());
        return (int) (total = linesOf(
            order.customer(),
            order.region(),
            today
          ))
          > limitFor(order.region());
        return (x = new int[] {
            firstOrder,
            secondOrder,
            thirdOrder,
          })
          == limitFor(order.region(), today);
        if (!(ready = isShippable(
          order.customer(),
          order.region(),
          today
        ))) return ship(order);
        if ((ready = isShippable(
              order.customer(),
              order.region(),
              today
            ))
            && isPaid(order.region()))
          return ship(order);
        if (ready
            || !(open = isShippable(
              order.customer(),
              order.region(),
              today
            ))) return ship(order);
        while ((line = reader.nextLine(
              order.customer(),
              order.region()
            )) != null) {
          read(line);
        }
        return (shippableOrder =
          linesOf(order.customer()))
          == limitFor(order.region());
        return (x = linesOf(orders))
            instanceof Order other
          && isPaid(other, order.region());
        return (x = linesOf(
          order.customer(),
          order.region()
        ).in(region, today)) > limit
          || ready && open;
        return (x = linesOf(
          order.customer(),
          order.region()
        ).in(region, today)) > limit && ready;
        return (first = second = linesOf(
          order.customer(),
          order.region(),
          today
        )) == limitFor(order.region());
        return (x = /* c */
          linesOf(
            order.customer(),
            order.region(),
            today
          )) == limitFor(order.region());
      }
    }
    ");
}

#[test]
fn brackets_before_a_line_comment_that_moves_past_the_operator_move_in_on_the_second_pass() {
    let source = "class A { void m() { \
                  return linesOf(firstOrder, secondOrder, thirdOrder)// c\n== orders ? paid : open; \
                  return (linesOf(firstOrder, secondOrder, thirdOrder))// c\n== orders ? paid : open; } }";
    let options =
        Options { line_width: line_width(40), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void m() {
        return linesOf(
          firstOrder,
          secondOrder,
          thirdOrder
        ) == orders // c
          ? paid
          : open;
        return (linesOf(
          firstOrder,
          secondOrder,
          thirdOrder
        )) == orders // c
          ? paid
          : open;
      }
    }
    ---------- Not idempotent (second pass) ----------
    class A {
      void m() {
        return linesOf(
            firstOrder,
            secondOrder,
            thirdOrder
          ) == orders // c
          ? paid
          : open;
        return (linesOf(
            firstOrder,
            secondOrder,
            thirdOrder
          )) == orders // c
          ? paid
          : open;
      }
    }
    ");
}

#[test]
fn closing_brackets_before_a_block_comment_that_starts_a_line_stay_moved_in() {
    let source = "class A { void m() { \
                  return linesOf(firstOrder, secondOrder, thirdOrder) ? ship(order) : hold(/* c */ firstOrder, secondOrder); \
                  return (linesOf(firstOrder, secondOrder, thirdOrder)) ? ship(order) : hold(/* c */ firstOrder, secondOrder); } }";
    let options =
        Options { line_width: line_width(36), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A {
      void m() {
        return linesOf(
            firstOrder,
            secondOrder,
            thirdOrder
          )
          ? ship(order)
          : hold(
              /* c */ firstOrder,
              secondOrder
            );
        return (linesOf(
            firstOrder,
            secondOrder,
            thirdOrder
          ))
          ? ship(order)
          : hold(
              /* c */ firstOrder,
              secondOrder
            );
      }
    }
    ");
}

#[test]
fn closing_brackets_after_a_wrapped_text_block_keep_the_code_after_them() {
    let source = r#"class A { void m() {
return ("""
  a
  """.formatted(order.customer(), order.region())) == limitFor(order.region(), today);
return (Object) """
  a
  """ == limitFor(order.region(), today);
return ((Object) """
  a
  """) == limitFor(order.region(), today);
if ((boolean) """
  a
  """.formatted(order.customer(), order.region())) return ship(order);
} }"#;
    let options = Options {
        line_width: line_width(44),
        indent_width: indent_width(2),
        text_blocks: true,
        ..Options::default()
    };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        return (
            """
            a
            """.formatted(
              order.customer(),
              order.region()
            )
          )
          == limitFor(order.region(), today);
        return (Object)
          """
          a
          """
          == limitFor(order.region(), today);
        return ((Object)
          """
          a
          """)
          == limitFor(order.region(), today);
        if ((boolean)
            """
            a
            """.formatted(
              order.customer(),
              order.region()
            )) return ship(order);
      }
    }
    "#);
}

#[test]
fn nested_operands_indent_past_their_operator() {
    let source = "class A { void m() { \
                  record(ab + firstFactorForIt * secondFactorForIt + thirdOperandXxxx); \
                  record(computeTotalFor(order.customer(), order.region()) + firstFactorForIt * secondFactorForIt + third); \
                  record(\"\" + order.lines().filter(line -> line.isOpenAndShippable()).count() + more); \
                  record(\"\" + values[computeIndexFor(order.customer(), order.region())] + more); \
                  record(ab + computeTotalFor(order.customer(), order.region()) > limitForIt); \
                  record(isShippable(order.customer(), order.region()) ? flag ? shipTheOrder(order) : holdIt(order) : hold(order)); \
                  record(ab + (firstOperandName * secondOperandName * thirdOperandName)); } }";
    check_contract_at_widths_and_modes(source);
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        record(
          ab
            + firstFactorForIt
              * secondFactorForIt
            + thirdOperandXxxx
        );
        record(
          computeTotalFor(
              order.customer(),
              order.region()
            )
            + firstFactorForIt
              * secondFactorForIt
            + third
        );
        record(
          ""
            + order
              .lines()
              .filter(line ->
                line.isOpenAndShippable()
              )
              .count()
            + more
        );
        record(
          ""
            + values[
              computeIndexFor(
                order.customer(),
                order.region()
              )
            ]
            + more
        );
        record(
          ab
              + computeTotalFor(
                order.customer(),
                order.region()
              )
            > limitForIt
        );
        record(
          isShippable(
              order.customer(),
              order.region()
            )
            ? flag
              ? shipTheOrder(order)
              : holdIt(order)
            : hold(order)
        );
        record(
          ab
            + (firstOperandName
              * secondOperandName
              * thirdOperandName)
        );
      }
    }
    "#);
}

#[test]
fn a_text_block_follows_the_operator_on_its_new_line() {
    let source = "class A { void m() { record(\"\" + \"\"\"\n    text\n    \"\"\"); \
                  record(\"\" + \"\"\"\n    text\n    \"\"\" + more); } }";
    let options =
        Options { line_width: line_width(44), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class A {
      void m() {
        record(
          ""
            + """
              text
              """
        );
        record(
          ""
            + """
              text
              """
            + more
        );
      }
    }
    "#);
    // With `text_blocks`, the opening `"""` follows the operator the same way.
    let text_blocks = Options { text_blocks: true, ..options.clone() };
    assert_eq!(
        format_stable_with_options(source, &text_blocks),
        format_stable_with_options(source, &options)
    );
}

#[test]
fn closing_brackets_that_end_a_chain_head_move_in_before_its_calls() {
    let source = "class C { void f() { \
                  assertThat(totalFor(order, customer, region)).isBetween(lowestTotal, highestTotal).isEqualTo(expected).describedAs(totalDescription); \
                  assertThat(totalFor(order, customer, region)) // total\n.isPositive().isEqualTo(expected); \
                  assertThat(totalFor(order, customer, region))\n// total\n.isPositive().isEqualTo(expected); \
                  assertThat(totals).isNotEmpty().containsExactly(firstExpectedTotal, secondExpectedTotal).isSorted(); \
                  newRequestBuilder().withHeader(authorizationHeader).withBody(requestBodyForOrders).build(); \
                  assertThat(\"\"\"\n        total\n        \"\"\").isNotEmpty().isEqualTo(expected); \
                  new Thread() { public void run() { work(); } }.start().join(); \
                  metastore = ((MetastoreConnector) runner.coordinator()).injector().getInstance(Metastore.class); \
                  schedule(() -> { work(); }, 500).thenRun(next).join(); } }";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    class C {
      void f() {
        assertThat(totalFor(
            order,
            customer,
            region
          ))
          .isBetween(
            lowestTotal,
            highestTotal
          )
          .isEqualTo(expected)
          .describedAs(totalDescription);
        assertThat(totalFor(
            order,
            customer,
            region
          )) // total
          .isPositive()
          .isEqualTo(expected);
        assertThat(totalFor(
            order,
            customer,
            region
          ))
          // total
          .isPositive()
          .isEqualTo(expected);
        assertThat(totals)
          .isNotEmpty()
          .containsExactly(
            firstExpectedTotal,
            secondExpectedTotal
          )
          .isSorted();
        newRequestBuilder()
          .withHeader(authorizationHeader)
          .withBody(requestBodyForOrders)
          .build();
        assertThat("""
          total
          """)
          .isNotEmpty()
          .isEqualTo(expected);
        new Thread() {
            public void run() {
              work();
            }
          }
          .start()
          .join();
        metastore = (
            (MetastoreConnector)
              runner.coordinator()
          )
          .injector()
          .getInstance(Metastore.class);
        schedule(() -> {
          work();
        }, 500)
          .thenRun(next)
          .join();
      }
    }
    "#);
}

#[test]
fn a_chain_breaks_when_its_last_call_breaks_after_a_call_with_a_lambda() {
    let source = "class C { void f() { \
                  Object r = items.filter(x -> x.ok()).forEach(x -> { use(x); }); \
                  Object q = items.filter(okay).forEach(x -> { use(x); }); } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        Object r = items
          .filter(x -> x.ok())
          .forEach(x -> {
            use(x);
          });
        Object q = items.filter(okay).forEach(x -> {
          use(x);
        });
      }
    }
    ");
}

#[test]
fn a_chain_breaks_when_a_group_before_the_last_breaks() {
    let source = "class C { void f() { Object u = items.forEach(x -> { use(x); }).count(); } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        Object u = items
          .forEach(x -> {
            use(x);
          })
          .count();
      }
    }
    ");
}

#[test]
fn a_comment_or_blank_line_between_members_breaks_a_chain_of_one_group() {
    let source = "class C { void f() { Object c = Stream.of(x) /* c */ .filter(y); \
                  a.b()\n\n.c(); foo.bar().baz()\n\n.qux(); d.e()\n.\nf(); } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        Object c = Stream.of(x) /* c */
          .filter(y);
        a.b()

          .c();
        foo
          .bar()
          .baz()

          .qux();
        d.e().f();
      }
    }
    ");
}

#[test]
fn a_blank_line_after_a_short_name_goes_where_a_layout_joins_the_first_call() {
    let source = "class C { boolean f() { \
                  run(o -> o\n\n.isOpenNowAndReady(a, b)); \
                  run((P) o -> o\n\n.isOpenNowAndReady(a, b)); \
                  run((o -> o\n\n.isOpenNowAndReady(a, b))); \
                  s = o\n\n.nameAndRegion(first, second) + tail; \
                  for (Line l : o\n\n.linesOf(first, second)) ship(l); \
                  switch (s) { case A -> o\n\n.isOpenNowAndReady(a, b); } \
                  return o\n\n.isReady(); } }";
    let options = Options { line_width: line_width(30), ..Options::default() };
    check_formatter_contract_with_options(source, &options).unwrap();
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      boolean f() {
        run(o -> o.isOpenNowAndReady(a, b));
        run((P) o -> o.isOpenNowAndReady(a, b));
        run((o -> o.isOpenNowAndReady(a, b)));
        s = o.nameAndRegion(first, second) + tail;
        for (Line l : o.linesOf(first, second))
          ship(l);
        switch (s) {
          case A -> o.isOpenNowAndReady(a, b);
        }
        return o

          .isReady();
      }
    }
    ");
}

#[test]
fn an_index_after_a_call_starts_a_group_unless_it_is_an_integer() {
    let source = "class C { void f() { \
                  Object b = aaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbb().cccccccccccccccccccccccccccc()[iiiiiiiiiiiiii].ddddddd(); \
                  Object n = aaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbb().cccccccccccccccccccccccccccc()[0].dddddddddddddd(); \
                  foo()[0].b(); foo()[i].b(); } }";
    assert_snapshot!(format_stable(source), @"
    class C {
      void f() {
        Object b = aaaaaaaaaaaaaaaaaaaaaaa
          .bbbbbbbbbbbbbbbbbbbbbbbbbb()
          .cccccccccccccccccccccccccccc()
          [iiiiiiiiiiiiii].ddddddd();
        Object n = aaaaaaaaaaaaaaaaaaaaaaa
          .bbbbbbbbbbbbbbbbbbbbbbbbbb()
          .cccccccccccccccccccccccccccc()[0]
          .dddddddddddddd();
        foo()[0].b();
        foo()[i].b();
      }
    }
    ");
}

#[test]
fn chains_after_a_parenthesized_head_break_before_every_later_call() {
    let source = "class C { void f() { \
                  Object z = (\"prefix-for-the-binding-name-\" + this.parent1.type.resolvedType.name \
                  + anotherVeryLong).aaaaaaaaaaa().bbbbbbbbbbbbbbbbbb().cccccccccccc(); \
                  Object w = ((Foo) this.parent1.type.resolvedType.someMember.fallbackTypeNameXYfallbackTypeNameXY)\
                  .aaaaaaaaaaa().bbbbbbbbbbbbbbbbbb().cccccccccccc(); \
                  Object y = (\"prefix-binding-\" + this.parent1.type.resolvedType.name + anotherVeryLong)\
                  .aaaaaaaaaaa().bbbbbbbbbbbbbbbbbb().cccccccccccc(); \
                  Object v = ((Foo) this.parent1.type.resolvedType.someMember.fallbackTypeNameXY)\
                  .aaaaaaaaaaa().bbbbbbbbbbbbbbbbbb().cccccccccccc(); \
                  Object a = foo(argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFourX)\
                  .aaaaaaaaaaa().bbbbbbbbbbbbbbbbbb().cccccccccccc(); } }";
    assert_snapshot!(format_stable(source), @r#"
    class C {
      void f() {
        Object z =
          ("prefix-for-the-binding-name-" + this.parent1.type.resolvedType.name + anotherVeryLong)
            .aaaaaaaaaaa()
            .bbbbbbbbbbbbbbbbbb()
            .cccccccccccc();
        Object w =
          ((Foo) this.parent1.type.resolvedType.someMember.fallbackTypeNameXYfallbackTypeNameXY)
            .aaaaaaaaaaa()
            .bbbbbbbbbbbbbbbbbb()
            .cccccccccccc();
        Object y = ("prefix-binding-" + this.parent1.type.resolvedType.name + anotherVeryLong)
          .aaaaaaaaaaa()
          .bbbbbbbbbbbbbbbbbb()
          .cccccccccccc();
        Object v = ((Foo) this.parent1.type.resolvedType.someMember.fallbackTypeNameXY)
          .aaaaaaaaaaa()
          .bbbbbbbbbbbbbbbbbb()
          .cccccccccccc();
        Object a = foo(argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFourX)
          .aaaaaaaaaaa()
          .bbbbbbbbbbbbbbbbbb()
          .cccccccccccc();
      }
    }
    "#);
}

#[test]
fn comments_around_a_grouped_argument_keep_the_arguments_apart() {
    let source = "class C { void f() { allOf(anyOf(lastStatement(), lambdaParent()), \
                  // Within a throwing runnable\n(t, s) -> throwingRunnable(s)); \
                  allOf(anyOf(lastStatement(), lambdaParent()),\n\
                  // Within a throwing runnable\n(t, s) -> throwingRunnable(s)); \
                  allOf(isLast(), /* block */ (t, s) -> { run(s); }); \
                  allOf(isLast(), (t, s) -> { run(s); } /* after */); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        allOf(
          anyOf(lastStatement(), lambdaParent()), // Within a throwing runnable
          (t, s) -> throwingRunnable(s)
        );
        allOf(
          anyOf(lastStatement(), lambdaParent()),
          // Within a throwing runnable
          (t, s) -> throwingRunnable(s)
        );
        allOf(
          isLast(),
          /* block */ (t, s) -> {
            run(s);
          }
        );
        allOf(
          isLast(),
          (t, s) -> {
            run(s);
          } /* after */
        );
      }
    }
    ");
}

#[test]
fn comments_starting_their_line_before_a_grouped_argument_keep_the_arguments_apart() {
    let source = "class C { void f() { allOf(isLast(),\n// own\nnew Runnable() { public void run() {} }); \
                  allOf(isLast()\n/* own */ , new Runnable() { public void run() {} }); \
                  allOf(isLast()\n/* own */ , (t, s) -> { run(s); }); } }";
    assert_snapshot!(fmt(source), @"
    class C {
      void f() {
        allOf(
          isLast(),
          // own
          new Runnable() {
            public void run() {}
          }
        );
        allOf(
          isLast(),
          /* own */ new Runnable() {
            public void run() {}
          }
        );
        allOf(
          isLast(),
          /* own */ (t, s) -> {
            run(s);
          }
        );
      }
    }
    ");
}

#[test]
fn instanceof_moves_the_keyword_below_its_operand() {
    let source = "class C { void f() { if (candidateValue instanceof Descriptor descriptor) {} } }";
    let options = Options { line_width: line_width(56), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        if (candidateValue
            instanceof Descriptor descriptor) {}
      }
    }
    ");
}

#[test]
fn instanceof_keeps_a_type_too_long_for_the_line_on_its_line() {
    let source = "class C { boolean f(Object o) { return o instanceof SomeVeryLongTypeNameHereThatIsLongerThanTheLine other; } }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      boolean f(Object o) {
        return o
          instanceof SomeVeryLongTypeNameHereThatIsLongerThanTheLine
            other;
      }
    }
    ");
}

#[test]
fn instanceof_type_pattern_breaks_before_its_binding() {
    let source = "class C { void f() { if (candidateValue instanceof QualifiedDescriptorType descriptorValue) {} } }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        if (candidateValue
            instanceof QualifiedDescriptorType
              descriptorValue) {}
      }
    }
    ");
}

#[test]
fn switch_type_pattern_breaks_before_its_binding() {
    let source = "class C { void f(Object value) { switch (value) { \
                  case QualifiedDescriptorType descriptorValue -> {} default -> {} } } }";
    let options = Options { line_width: line_width(44), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f(Object value) {
        switch (value) {
          case QualifiedDescriptorType
            descriptorValue -> {}
          default -> {}
        }
      }
    }
    ");
}

#[test]
fn switch_pattern_guard_can_break_after_the_binding() {
    let source = "class C { void f(Object value) { switch (value) { \
                  case Descriptor descriptorValue when descriptorValue.isReady() -> {} default -> {} } } }";
    let options =
        Options { line_width: line_width(60), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f(Object value) {
        switch (value) {
          case Descriptor descriptorValue
              when descriptorValue.isReady() -> {}
          default -> {}
        }
      }
    }
    ");

    let options = Options { line_width: line_width(42), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f(Object value) {
        switch (value) {
          case Descriptor descriptorValue
              when descriptorValue.isReady()
                -> {}
          default -> {}
        }
      }
    }
    ");
}

#[test]
fn a_wrapped_case_label_indents_its_later_lines_twice() {
    let source = "class C { void f() { \
                  switch (tree) { case MethodTree method when method.isConstructor() -> { check(method); } \
                  default -> {} } \
                  switch (shape) { case Point(int xCoordinate, int yCoordinate, int zCoordinate) -> {} \
                  case FirstRecordName firstName, SecondRecordName secondName -> {} \
                  case Point(int xCoordinate, int yCoordinate, int zCoordinate) when xCoordinate > 0 -> {} \
                  case Point(int _, int _, int zCoordinateOfThePoint), Origin _ -> {} \
                  case\n// moved\nPoint(int xCoordinate, int yCoordinate, int zCoordinate) when xCoordinate > 0 -> {} \
                  default -> {} } \
                  switch (state) { case FIRST_CONSTANT, SECOND_CONSTANT, THIRD_CONSTANT_LONGER: break; \
                  case\n/* moved */\nLAST: break; default: } } }";
    // The class and method add 4 columns to the design's 50-column example.
    let options =
        Options { line_width: line_width(54), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        switch (tree) {
          case MethodTree method
              when method.isConstructor() -> {
            check(method);
          }
          default -> {}
        }
        switch (shape) {
          case Point(
            int xCoordinate,
            int yCoordinate,
            int zCoordinate
          ) -> {}
          case FirstRecordName firstName,
              SecondRecordName secondName -> {}
          case Point(
                int xCoordinate,
                int yCoordinate,
                int zCoordinate
              )
              when xCoordinate > 0 -> {}
          case Point(
                int _,
                int _,
                int zCoordinateOfThePoint
              ),
              Origin _ -> {}
          case
              // moved
              Point(
                int xCoordinate,
                int yCoordinate,
                int zCoordinate
              )
              when xCoordinate > 0 -> {}
          default -> {}
        }
        switch (state) {
          case FIRST_CONSTANT,
              SECOND_CONSTANT,
              THIRD_CONSTANT_LONGER:
            break;
          case
              /* moved */
              LAST:
            break;
          default:
        }
      }
    }
    ");
}

#[test]
fn record_type_pattern_breaks_before_its_binding() {
    let source = "class C { void f() { if (value instanceof Box(QualifiedDescriptorType descriptorValue)) {} } }";
    let options = Options { line_width: line_width(48), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        if (value
            instanceof Box(
              QualifiedDescriptorType
                descriptorValue
            )) {}
      }
    }
    ");
}

#[test]
fn type_pattern_binding_break_keeps_comments() {
    let source = "class C { void f() { if (value instanceof QualifiedDescriptorType /* binding */ descriptorValue) {} \
                  if (value instanceof QualifiedDescriptorType // binding\n descriptorValue) {} } }";
    let options = Options { line_width: line_width(60), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        if (value
            instanceof QualifiedDescriptorType
              /* binding */ descriptorValue) {}
        if (value
            instanceof QualifiedDescriptorType // binding
              descriptorValue) {}
      }
    }
    ");
}

#[test]
fn type_pattern_bindings_follow_configured_widths() {
    let sources = [
        "class C { void f() { if (value instanceof Descriptor descriptorValue) {} } }",
        "class C { void f(Object value) { switch (value) { case Descriptor descriptorValue -> {} default -> {} } } }",
        "class C { void f() { if (value instanceof Box(Descriptor descriptorValue)) {} } }",
        "class C { void f() { if (value instanceof final @A Descriptor /* b */ descriptorValue) {} } }",
    ];
    for width in [50, 60, 80, 100] {
        for indent in [2, 4] {
            let options = Options {
                line_width: line_width(width),
                indent_width: indent_width(indent),
                ..Options::default()
            };
            for source in sources {
                let formatted = format_stable_with_options(source, &options);
                assert!(formatted.lines().all(|line| line.len() <= usize::from(width)));
            }
        }
    }
}

#[test]
fn dimensions_assert_messages_and_method_references_wrap() {
    let source = r#"class C {
        int[][] sizes() { return new int[firstDimension][secondDimension]; }
        void check() { assert someCondition : "message text"; }
        Object reference() { return this::referenceMethodName; }
    }"#;
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      int[][] sizes() {
        return new int[
          firstDimension
        ][secondDimension];
      }

      void check() {
        assert someCondition
          : "message text";
      }

      Object reference() {
        return this
          ::referenceMethodName;
      }
    }
    "#);
}

#[test]
fn members_after_their_object_break_as_their_context_allows() {
    let source = "class C {
        void f() {
            Runnable r = queue.forRegion(region)::poll;
            consume(queue.forRegion(region)::poll);
            consume(forRegionOf(regionName).poll);
            Object v = forRegionOf(regionName).poll;
            consume(this::someLongMethodReferenceName);
            Runnable s = this::someLongMethodReferenceName;
            consume(queue::poll);
        }
    }";
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Runnable r =
          queue.forRegion(
            region
          )::poll;
        consume(
          queue.forRegion(region)
            ::poll
        );
        consume(
          forRegionOf(regionName)
            .poll
        );
        Object v = forRegionOf(
          regionName
        ).poll;
        consume(
          this
            ::someLongMethodReferenceName
        );
        Runnable s =
          this
            ::someLongMethodReferenceName;
        consume(queue::poll);
      }
    }
    ");
}

#[test]
fn a_member_value_breaks_after_its_object_for_a_parenthesized_name_target() {
    let source = "class C {
        void f() {
            x = values[index].field;
            (x) = values[index].field;
            this.x = values[index].field;
        }
    }";
    let options =
        Options { line_width: line_width(24), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        x = values[index]
          .field;
        (x) = values[index]
          .field;
        this.x = values[
          index
        ].field;
      }
    }
    ");
}

#[test]
fn members_after_a_chains_last_call_follow_the_chain() {
    let source = "class C {
        void f() {
            Object v = queue.forRegion(region).poll;
            consume(queue.forRegion(region).poll);
            consume(queues.byRegion(r).byShard(s).poll);
            Runnable p = queues.byRegion(r).byShard(s).poll::run;
            if (queues.byRegion(r).byShard(s).poll) {}
            if (q.forRegion(r).pollingQueueName) {}
            if (q.forRegion(r) // c
                .poll) {}
            consume(this.firstField.second.third);
        }
    }";
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Object v =
          queue.forRegion(
            region
          ).poll;
        consume(
          queue.forRegion(region)
            .poll
        );
        consume(
          queues
            .byRegion(r)
            .byShard(s).poll
        );
        Runnable p = queues
          .byRegion(r)
          .byShard(s).poll::run;
        if (queues
            .byRegion(r)
            .byShard(s).poll) {}
        if (q.forRegion(r)
            .pollingQueueName) {}
        if (q.forRegion(r) // c
            .poll) {}
        consume(
          this.firstField.second
            .third
        );
      }
    }
    ");
}

#[test]
fn method_references_on_a_field_chain_start_on_the_operator_line() {
    let source = "class C {
        void f() {
            Object o = registry.regions.forRegions.poll::method;
            Object p = this.registry.regions.forRegions.poll::method;
        }
    }";
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Object o = registry
          .regions.forRegions.poll
          ::method;
        Object p = this.registry
          .regions.forRegions.poll
          ::method;
      }
    }
    ");
}

#[test]
fn fields_break_after_a_parenthesized_object_but_not_in_a_chain_head() {
    let source = "class C {
        void f() {
            Binding binding = (Binding) this.environment.create(ref);
            Binding created = ((Binding) other).environment.createTheBinding(ref);
            Binding indexed = (Binding) this.bindings[index].create(ref);
            Binding[] types = ((Binding) binding).argumentTypesOfTheBinding;
        }
    }";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      void f() {
        Binding binding =
          (Binding) this.environment.create(ref);
        Binding created = (
          (Binding) other
        ).environment.createTheBinding(ref);
        Binding indexed =
          (Binding) this.bindings[index].create(ref);
        Binding[] types = ((Binding) binding)
          .argumentTypesOfTheBinding;
      }
    }
    ");
}

#[test]
fn operators_break_before_the_operator() {
    let statements = "class Example { void run() { \
        if (order.isPaid() && order.isShippable() && !order.isOnHold()) { ship(order); } \
        String label = order.customer().displayName() + suffix; \
        for (ResourceGroupFactory factory : plugin.resourceGroupFactories()) { register(factory); } \
        invoice.setTotal(order.basePrice() * order.quantity() + shippingCostFor(order.region()) \
        - discountFor(order.customer())); \
        Supplier<Order> next = pendingOrderQueues.forRegion(currentRegion)::poll; \
        try { parse(input); } catch (IllegalArgumentException | IllegalStateException exception) { log(exception); } } }";
    let declaration = "class Example { \
        static <T extends Comparable<? super T> & Serializable & Cloneable> T largest(List<T> items) { \
        return Collections.max(items); } }";
    // The class and method add 2 and 4 columns to the design's 50-column examples.
    let at = |width| Options {
        line_width: line_width(width),
        indent_width: indent_width(2),
        ..Options::default()
    };

    assert_snapshot!(format_stable_with_options(statements, &at(54)), @"
    class Example {
      void run() {
        if (order.isPaid()
            && order.isShippable()
            && !order.isOnHold()) {
          ship(order);
        }
        String label =
          order.customer().displayName() + suffix;
        for (ResourceGroupFactory factory :
            plugin.resourceGroupFactories()) {
          register(factory);
        }
        invoice.setTotal(
          order.basePrice() * order.quantity()
            + shippingCostFor(order.region())
            - discountFor(order.customer())
        );
        Supplier<Order> next =
          pendingOrderQueues.forRegion(
            currentRegion
          )::poll;
        try {
          parse(input);
        } catch (IllegalArgumentException
            | IllegalStateException exception) {
          log(exception);
        }
      }
    }
    ");
    assert_snapshot!(format_stable_with_options(declaration, &at(52)), @"
    class Example {
      static <
        T extends Comparable<? super T>
          & Serializable
          & Cloneable
      > T largest(List<T> items) {
        return Collections.max(items);
      }
    }
    ");
}

/// A cast is placed as a prefix operator, so the line breaks after `=` first,
/// then after the cast's `)`, and never inside its parentheses.
#[test]
fn casts_break_after_the_operator_then_after_their_closing_paren() {
    let source = "class Example { void run() { \
        int total = (int) totalFor(order, customer, shippingRegion, currency); \
        String nameForTheInvoice = (String) store.get(KEY); \
        Map<String, List<OrderLine>> lines = (Map<String, List<OrderLine>>) session.getAttribute(LINES_KEY); \
        Runnable undo = (Runnable & Serializable) () -> { lines.clear(); }; } }";
    // The class and method add 4 columns to the design's 50-column example.
    let options =
        Options { line_width: line_width(54), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class Example {
      void run() {
        int total = (int) totalFor(
          order,
          customer,
          shippingRegion,
          currency
        );
        String nameForTheInvoice =
          (String) store.get(KEY);
        Map<String, List<OrderLine>> lines =
          (Map<String, List<OrderLine>>)
            session.getAttribute(LINES_KEY);
        Runnable undo = (Runnable & Serializable) () -> {
          lines.clear();
        };
      }
    }
    ");
}

/// The break after a cast's `)` does not stand in for the break after `=`:
/// the line breaks after `=` when it does not fit up to the operand's `(`.
#[test]
fn a_cast_of_a_call_breaks_after_the_operator_before_its_closing_paren() {
    let source = "class Example { void run() { \
        InvoiceSummary summary = (InvoiceSummary) invoiceRepository.findSummary(customer, region); } }";
    let options =
        Options { line_width: line_width(54), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class Example {
      void run() {
        InvoiceSummary summary =
          (InvoiceSummary) invoiceRepository.findSummary(
            customer,
            region
          );
      }
    }
    ");
}

/// A cast of a cast breaks after the outer `)` before the inner cast's types.
#[test]
fn a_cast_of_a_cast_breaks_after_the_outer_closing_paren_first() {
    let source = "class Example { void run() { \
        Object lines = (Comparable<Object>) (Map<String, List<OrderLine>>) session.getAttribute(KEY); } }";
    let options =
        Options { line_width: line_width(54), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class Example {
      void run() {
        Object lines =
          (Comparable<Object>)
            (Map<String, List<OrderLine>>)
              session.getAttribute(KEY);
      }
    }
    ");
}

#[test]
fn assert_messages_and_method_references_wrap_before_a_multiline_suffix() {
    let source = r#"class C {
        void check() {
            assert pendingJobIsReady : message((Object x) -> { return x; });
            assert isReady // trails the condition
            : "failure";
        }
        Object reference() {
            return longFactoryInstance::</* format
            on two lines */String>create;
        }
    }"#;
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      void check() {
        assert pendingJobIsReady
          : message(
            (Object x) -> {
              return x;
            }
          );
        assert isReady // trails the condition
          : "failure";
      }

      Object reference() {
        return longFactoryInstance
          ::<
            /* format
                on two lines */ String
          >create;
      }
    }
    "#);
}

#[test]
fn qualified_names_wrap_after_enclosing_breaks() {
    let source = r"
    package com.example.deliberately.lengthy.packagename;
    import com.example.deliberately.lengthy.ImportedName;
    class C {
      java.util.concurrent.ConcurrentHashMap<String, String> map;
      Object make() { return new java.util.concurrent.ConcurrentHashMap(); }
      Object fields() { return some.deeply.nested.field.access.chain; }
      Object cast(Object o) { return (java.util.concurrent.ConcurrentMap) o; }
      boolean check(Object o) { return o instanceof java.util.concurrent.ConcurrentMap; }
      boolean shorter(Object o) { return o instanceof example.QualifiedName; }
      Object member() { return this.someVeryLongFieldName; }
      Object nestedMember() { return this.someVeryLongFieldName.member; }
      Object commented() { return some.deeply /* left */ . /* right */ nested.field.access.chain; }
      Object commentedOwnLine() { return abcdefghijklmnop
        /* own line */ .secondPortion.middleSuffix.thirdTail; }
      java.util /* left */ . /* right */ concurrent.ConcurrentHashMap<String, String> map2;
    }
    ";
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    package com.example.deliberately.lengthy.packagename;

    import com.example.deliberately.lengthy.ImportedName;

    class C {
      java.util.concurrent
        .ConcurrentHashMap<
          String,
          String
        > map;

      Object make() {
        return new java.util
          .concurrent
          .ConcurrentHashMap();
      }

      Object fields() {
        return some.deeply.nested
          .field.access.chain;
      }

      Object cast(Object o) {
        return (java.util
          .concurrent
          .ConcurrentMap) o;
      }

      boolean check(Object o) {
        return o
          instanceof java.util
            .concurrent
            .ConcurrentMap;
      }

      boolean shorter(Object o) {
        return o
          instanceof example
            .QualifiedName;
      }

      Object member() {
        return this
          .someVeryLongFieldName;
      }

      Object nestedMember() {
        return this
          .someVeryLongFieldName
          .member;
      }

      Object commented() {
        return some
          .deeply /* left */
          ./* right */ nested
          .field.access.chain;
      }

      Object commentedOwnLine() {
        return abcdefghijklmnop
          /* own line */ .secondPortion
          .middleSuffix.thirdTail;
      }

      java.util /* left */
        ./* right */ concurrent
        .ConcurrentHashMap<
          String,
          String
        > map2;
    }
    ");
}

#[test]
fn dotted_names_break_as_field_accesses() {
    let source = "
    class C {
      void f() {
        x = registry.regions.forRegions.poll++;
        switch (registry.regions.forRegions.poll) {}
      }
    }
    ";
    let options =
        Options { line_width: line_width(30), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        x = registry.regions
          .forRegions.poll++;
        switch (registry.regions
            .forRegions.poll) {}
      }
    }
    ");
}

#[test]
fn qualified_type_arguments_wrap_before_dots() {
    let source = "
    class C {
      abcdefgh.ABCDEFGH<IJKL, MNOP>.IJKLMNOP<QRS> value;
      void f() {
        name = new abcde.Example<VeryLongFirstArg, VeryLongSecondArg>();
      }
    }
    ";
    let options =
        Options { line_width: line_width(31), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    class C {
      abcdefgh.ABCDEFGH<
        IJKL,
        MNOP
      >.IJKLMNOP<QRS> value;

      void f() {
        name = new abcde.Example<
          VeryLongFirstArg,
          VeryLongSecondArg
        >();
      }
    }
    "#);
}

#[test]
fn qualified_names_stay_together_at_header_and_suffix_breaks() {
    let source = "
    class C {
      void f() { if (!holder.inner.longMethodName()) { consume(); } }
      int read(int value) { return switch (value) {
        case Codes.FIRST, // original
        Codes.SECOND -> 1; default -> 0;
      }; }
    }
    ";
    let options =
        Options { line_width: line_width(36), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f() {
        if (
          !holder.inner.longMethodName()
        ) {
          consume();
        }
      }

      int read(int value) {
        return switch (value) {
          case Codes.FIRST, // original
              Codes.SECOND -> 1;
          default -> 0;
        };
      }
    }
    ");
}
