//! Type, member, constructor, and initializer declarations.

use insta::assert_snapshot;
use robusta_formatter::{JavadocOptions, LineEnding, Options};

use crate::fixtures::{
    assert_examples_print_as_shown, check_contract_at_widths_and_modes, check_formatter_contract,
    format_source as fmt, format_source_with_options as fmt_with_options,
    format_stable_with_options, indent_width, line_width,
};

fixture_tests! {
    golden_methods_file => "declarations/methods";
    golden_class_inheritance_file => "declarations/class-inheritance";
    golden_anonymous_class_bodies_file => "declarations/anonymous-class-bodies";
    golden_initializer_blocks_file => "declarations/initializer-blocks";
    golden_sealed_type_headers_file => "declarations/sealed-type-headers";
    golden_records_file => "declarations/records";
    golden_core_modifiers_file => "declarations/core-modifiers";
    golden_flexible_constructor_bodies_file => "declarations/flexible-constructor-bodies";
    golden_varargs_file => "declarations/varargs";
    golden_receiver_parameters_file => "declarations/receiver-parameters";
    golden_declarator_dimensions_file => "declarations/declarator-dimensions";
    golden_interface_file => "declarations/interface";
    golden_enum_file => "declarations/enum";
    golden_enum_constant_bodies_file => "declarations/enum-constant-bodies";
    golden_nested_types_file => "declarations/nested-types";
    golden_annotation_interface_file => "declarations/annotation-interface";
    golden_local_types_file => "declarations/local-types";
    golden_contextual_keyword_identifiers_file => "declarations/contextual-keyword-identifiers";
}

#[test]
fn empty_initializer_blocks_collapse() {
    let source = "class C { static {} {} }";
    assert_snapshot!(fmt(source), @"
    class C {
      static {}

      {}
    }
    ");
}

/// An escaped contextual keyword is the keyword (JLS §3.2, §3.9), and the
/// formatter prints a keyword in its canonical spelling — the policy it already
/// applies to `cl\u0061ss`. The token stream still has to verify across that
/// rewrite.
#[test]
fn escaped_contextual_keyword_survives_the_formatter_contract() {
    let source = "rec\\u006frd Point(int x) {}\n";
    check_formatter_contract(source).expect("escaped contextual keyword must verify");
}

#[test]
fn comments_after_type_keywords_stay_in_place() {
    let source = "public class /* a */ A<T> {} @B interface /* b */ I {} enum /* c */ E { X } \
                  record /* d */ R() {} @interface /* e */ N {} class // f\nC extends D {}";
    assert_snapshot!(fmt(source), @"
    public class /* a */ A<T> {}

    @B
    interface /* b */ I {}

    enum /* c */ E {
      X,
    }

    record /* d */ R() {}

    @interface /* e */ N {}

    class // f
    C extends D {}
    ");
}

#[test]
fn comment_runs_after_type_clauses_keep_the_brace_on_the_header_line() {
    for head in [
        "class A extends B",
        "class A implements B, C",
        "sealed class A permits B, C",
        "interface A extends B, C",
        "sealed interface A permits B, C",
        "enum A implements B, C",
        "record A(int x) implements B, C",
    ] {
        for (run, formatted) in
            [("/* a */ // c", "/* a */ { // c\n}"), ("/* a */ /* c */", "/* a */ /* c */ {}")]
        {
            let source = format!("{head} {run}\n{{}}");
            assert_eq!(fmt(&source), format!("{head} {formatted}\n"));
            check_contract_at_widths_and_modes(&source);
        }
    }
}

#[test]
fn type_clause_comment_runs_keep_multiline_and_own_line_boundaries() {
    for head in [
        "class A extends B",
        "class A<T> extends B<T> implements C, D",
        "sealed class A extends B implements C permits D, E",
        "interface A extends B, C",
        "sealed interface A extends B permits C, D",
        "enum A implements B, C",
        "record A(int x) implements B, C",
    ] {
        for run in [
            " /* a */ /* b */ // c\n",
            " /* a\n b */ // c\n",
            " /* a\n b */ /* c */\n",
            " /* a */ // b\n// c\n",
            " /* a */\n/* b */ // c\n",
            " /** */ /* a */ // c\n",
            " /* a */\n/** b */\n",
        ] {
            let source = format!("class Outer {{ {head}{run}{{}} }}");
            check_contract_at_widths_and_modes(&source);
        }
    }
}

#[test]
fn comments_before_implements_and_throws_drop_the_blank_line_before_them() {
    let source = "class Order extends Base

    // Marks it as priced.
    implements Priced {

  void pay()

      // Thrown when the card fails.
      throws Failure {}
}";
    assert_snapshot!(fmt(source), @"
    class Order extends Base
        // Marks it as priced.
        implements Priced {

      void pay()
          // Thrown when the card fails.
          throws Failure {}
    }
    ");
}

#[test]
fn type_bodies_keep_a_blank_line_after_their_brace() {
    let source = "class A { // c


  int x;
  void f() {

    Runnable r = () -> {

      g();
    };
    if (r != null) {

      g();
    }
  }
}
interface I {

  // leads f
  void f();
}
enum E {

  A {

    void f() {}
  }
}
record R() {

  static int x;
}
@interface N {

  int v();
}
class B {
  Object o = new Object() {

    int y;
  };
  class Empty {

  }
}";
    assert_snapshot!(fmt(source), @"
    class A { // c

      int x;

      void f() {
        Runnable r = () -> {
          g();
        };
        if (r != null) {
          g();
        }
      }
    }

    interface I {

      // leads f
      void f();
    }

    enum E {

      A {

        void f() {}
      },
    }

    record R() {

      static int x;
    }

    @interface N {

      int v();
    }

    class B {
      Object o = new Object() {

        int y;
      };

      class Empty {}
    }
    ");
}

#[test]
fn comments_before_extends_and_permits_drop_the_blank_line_before_them() {
    let source = "sealed class Order

// Shares the base.
extends Base

/* Lists the kinds. */
permits Online, Store {}
interface Priced

// Adds the currency.
extends Valued {}";
    assert_snapshot!(fmt(source), @"
    sealed class Order
        // Shares the base.
        extends Base
        /* Lists the kinds. */
        permits Online, Store {}

    interface Priced
        // Adds the currency.
        extends Valued {}
    ");
}

#[test]
fn comments_after_a_clause_keyword_lead_its_first_entry() {
    for (head, tail) in [
        ("class D extends", " E {}"),
        ("interface I extends", " J {}"),
        ("class A implements", " B {}"),
        ("sealed class A permits", " B {}"),
        ("class A {\n  void f() throws", " E {}\n}"),
    ] {
        let source = format!("{head} /* c */{tail}");
        assert_eq!(fmt(&source), format!("{source}\n"));
        for comment in [" /* c */", " // c\n", "\n// c\n"] {
            check_contract_at_widths_and_modes(&format!("{head}{comment}{tail}"));
        }
    }
}

/// A bound stays after `extends`: the line breaks before the keyword where
/// the parameter does not fit, and otherwise inside the bound. A bound that
/// moves with `extends` is indented past its line.
#[test]
fn a_type_parameter_bound_stays_with_extends() {
    let source = "class Registry<P extends TypeThatIsLongerThanTheLine> {} \
                  class Cache<K extends Map<String, List<Integer>>> {} \
                  class Sorted<T extends Comparable<T> & Serializable & Cloneable> {} \
                  class Ranked<SortedElement extends Comparable<? super SortedElement> \
                  & Serializable> {} \
                  class Holder { <P extends TypeThatIsLongerThanTheLine> void put() {} \
                  <K extends Map<String, List<Integer>>> void get() {} \
                  <SortedElement extends Comparable<? super SortedElement> & Serializable> \
                  void sort() {} }";
    let options = Options { line_width: line_width(32), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class Registry<
        P
            extends TypeThatIsLongerThanTheLine
        > {}

    class Cache<
        K extends Map<
                String,
                List<Integer>>> {}

    class Sorted<
        T extends Comparable<T>
            & Serializable
            & Cloneable> {}

    class Ranked<
        SortedElement
            extends Comparable<
                    ? super
                        SortedElement
                    >
                & Serializable> {}

    class Holder {
      <
        P
          extends TypeThatIsLongerThanTheLine
      > void put() {}

      <
        K extends Map<
          String,
          List<Integer>
        >
      > void get() {}

      <
        SortedElement
          extends Comparable<
            ? super SortedElement
          >
            & Serializable
      > void sort() {}
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn type_parameter_breaks_before_extends_when_the_name_and_keyword_do_not_fit() {
    let source = "class C<FirstTypeParameterIsQuiteLong extends Bound> extends Base {} \
                  class D { <FirstTypeParameterIsQuiteLong extends Bound> void f() {} }";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C<
            FirstTypeParameterIsQuiteLong
                extends Bound>
        extends Base {}

    class D {
      <
        FirstTypeParameterIsQuiteLong
          extends Bound
      > void f() {}
    }
    ");
}

/// Each clause keyword stays with its first entry, even one too long for the
/// line, and an entry after it that does not fit takes its own line, indented
/// twice past the clause's line.
#[test]
fn every_clause_keyword_keeps_its_first_entry() {
    let source = "class A extends SomeVeryLongSuperclassNameThatCannotFit {} \
                  class B implements SomeVeryLongInterfaceNameThatCannotFit {} \
                  sealed interface C permits SomePermittedSubclassNameThatCannotFit {} \
                  class D { void settle() throws InsufficientFundsForTransferException {} } \
                  interface E extends FirstInterfaceName, SecondInterfaceName, ThirdName {} \
                  class F implements FirstInterfaceName, SecondInterfaceName, ThirdName {} \
                  sealed interface G permits FirstSubclassName, SecondSubclassName, ThirdName {} \
                  class H { void settle() throws FirstExceptionName, SecondExceptionName {} }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class A
        extends SomeVeryLongSuperclassNameThatCannotFit {}

    class B
        implements SomeVeryLongInterfaceNameThatCannotFit {}

    sealed interface C
        permits SomePermittedSubclassNameThatCannotFit {}

    class D {
      void settle()
          throws InsufficientFundsForTransferException {}
    }

    interface E
        extends FirstInterfaceName,
            SecondInterfaceName,
            ThirdName {}

    class F
        implements FirstInterfaceName,
            SecondInterfaceName,
            ThirdName {}

    sealed interface G
        permits FirstSubclassName,
            SecondSubclassName,
            ThirdName {}

    class H {
      void settle()
          throws FirstExceptionName,
              SecondExceptionName {}
    }
    ");
}

#[test]
fn a_single_clause_entry_stays_after_its_keyword() {
    let source = "class C { \
                  void f(Customer customer, List<Item> items, Discount discount) \
                  throws SomeExceptionWithALongNameX {} \
                  void g() throws SomeExceptionWithALongNameX {} } \
                  record R(Customer customer, List<Item> items, Discount discount) \
                  implements SomeInterfaceWithALongName {}";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void f(
        Customer customer,
        List<Item> items,
        Discount discount
      ) throws SomeExceptionWithALongNameX {}

      void g()
          throws SomeExceptionWithALongNameX {}
    }

    record R(
      Customer customer,
      List<Item> items,
      Discount discount
    ) implements SomeInterfaceWithALongName {}
    ");
}

#[test]
fn declaration_clauses_keep_the_keyword_with_the_first_entry() {
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    let examples = [
        "Invoice readInvoice(Path path, Charset charset)
    throws IOException {
  return parse(path, charset);
}
",
        "void transfer(
  Account source,
  Account target,
  Money amount
) throws InsufficientFundsException,
    AccountLockedException {
  ledger.move(source, target, amount);
}
",
        "record OrderLine(
  Item item,
  int quantity,
  Region region
) implements Comparable<OrderLine>,
    Serializable {}
",
        "class OrderRepository
    implements TransactionalRepositoryWithAuditing {}
",
        "void settle()
    throws InsufficientFundsForTransferException {}
",
        "@interface Retry {
  int maximumAttemptsBeforeGivingUp()
      default DEFAULT_MAXIMUM_ATTEMPTS;
}
",
    ];
    assert_examples_print_as_shown(&examples, &options);
}

/// An element's `default` keeps its value, starts a new line where the
/// clause does not fit, and the value breaks after it as it does anywhere.
#[test]
fn an_annotation_element_default_wraps_as_a_throws_clause() {
    let source = "@interface Retry { \
                  String[] retryOn() default {\"IllegalStateException\", \"IllegalArgumentException\"}; \
                  Limit limit() default @Limit(maximum = DEFAULT_MAXIMUM, unit = TimeUnit.SECONDS); \
                  int delayInMilliseconds() default INITIAL_DELAY * BACKOFF_MULTIPLIER * BACKOFF_MULTIPLIER; \
                  int attempts() default 3; }";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @r#"
    @interface Retry {
      String[] retryOn()
          default {
            "IllegalStateException",
            "IllegalArgumentException",
          };

      Limit limit()
          default @Limit(
            maximum = DEFAULT_MAXIMUM,
            unit = TimeUnit.SECONDS
          );

      int delayInMilliseconds()
          default INITIAL_DELAY
            * BACKOFF_MULTIPLIER
            * BACKOFF_MULTIPLIER;

      int attempts() default 3;
    }
    "#);
    check_contract_at_widths_and_modes(source);
}

#[test]
fn method_headers_break_after_type_parameters_before_the_return_type() {
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    let examples = [
        "public Map<Customer, List<Invoice>>
    invoicesForRegion(Region region) {
  return groupByCustomer(invoices, region);
}
",
        "static <R extends Region, I>
    Map<R, List<I>> invoicesGroupedByRegion(
      List<I> invoices,
      Function<I, R> regionOf
    ) {
  return groupBy(invoices, regionOf);
}
",
        "static <R extends Region, I extends Invoice>
    Map<R, List<Map.Entry<I, Customer>>>
        invoiceEntriesByRegion(List<I> all)
            throws IOException {
  return groupEntries(all);
}
",
    ];
    assert_examples_print_as_shown(&examples, &options);
}

/// A comment after the type parameters neither breaks them nor the return type.
#[test]
fn comments_after_method_type_parameters_keep_the_break_after_them() {
    let source = "class C { <T> // c\nLongTypeName<T> longMethodName(T value) { return null; } \
                  static <R extends Region, I> /* c */ Map<R, List<I>> \
                  invoicesGroupedByRegion(List<I> invoices) { return null; } }";
    let options =
        Options { line_width: line_width(36), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      <T> // c
          LongTypeName<T>
              longMethodName(T value) {
        return null;
      }

      static <R extends Region, I>
          /* c */ Map<R, List<I>>
              invoicesGroupedByRegion(
                List<I> invoices
              ) {
        return null;
      }
    }
    ");
}

/// Comments ending the line of the type parameters with a block comment stay
/// there while the line fits, and otherwise move past the break after them.
#[test]
fn block_comments_ending_the_type_parameters_line_move_past_the_break() {
    let source = "class C { static <R extends Region, I extends Invoice> /* c */\n\
                  Map<R, List<I>> invoicesFor(List<I> all) { return null; } \
                  static <R extends Region, I extends Invoice> /* c */ // d\n\
                  Map<R, List<I>> invoicesFor(List<I> all) { return null; } \
                  static <R extends Region, I> /* c */ // d\n\
                  Map<R, List<I>> invoicesFor(List<I> all) { return null; } }";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      static <R extends Region, I extends Invoice>
          /* c */ Map<R, List<I>> invoicesFor(
            List<I> all
          ) {
        return null;
      }

      static <R extends Region, I extends Invoice>
          /* c */ // d
          Map<R, List<I>> invoicesFor(List<I> all) {
        return null;
      }

      static <R extends Region, I> /* c */ // d
          Map<R, List<I>> invoicesFor(List<I> all) {
        return null;
      }
    }
    ");
}

/// The return type or name on the last line of a comment spanning lines stays
/// there, and a parameter list or initializer that breaks is indented once.
#[test]
fn code_after_a_comment_spanning_lines_stays_on_its_last_line() {
    let source = "class C { static <R extends Region, I> /* a\n  b */ // c\n\
                  Map<R, List<I>> invoicesGroupedByRegion(List<I> invoices, \
                  Function<I, R> regionOf) { return groupBy(invoices, regionOf); } \
                  static <R extends Region, I> /* a\n  b */ Map<R, List<I>> \
                  invoicesGroupedByRegion(List<I> invoices, Function<I, R> regionOf) {} \
                  static <R extends Region, I> /* a\n  b\n\n   c */\n\
                  Map<R, List<I>> invoicesGroupedByRegion(List<I> invoices) {} \
                  static <R, I> /* a\n  b */ Map<R, I> regionOf(I invoice) {} \
                  static Map<R, List<I>> /* a\n  b */ \
                  invoicesGroupedByRegion(List<I> invoices, Function<I, R> regionOf) {} \
                  <T extends Comparable<T>> /* a\n  b */ \
                  C(T first, T second, T third, T fourth, T fifth) {} \
                  Map<String, List<Integer>> /* a\n  b */ countsByRegion = \
                  computeCountsByRegion(today); }";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      static <R extends Region, I> /* a
      b */ Map<R, List<I>> invoicesGroupedByRegion( // c
        List<I> invoices,
        Function<I, R> regionOf
      ) {
        return groupBy(invoices, regionOf);
      }

      static <R extends Region, I> /* a
      b */ Map<R, List<I>> invoicesGroupedByRegion(
        List<I> invoices,
        Function<I, R> regionOf
      ) {}

      static <R extends Region, I> /* a
      b

       c */ Map<R, List<I>> invoicesGroupedByRegion(
        List<I> invoices
      ) {}

      static <R, I> /* a
      b */ Map<R, I> regionOf(I invoice) {}

      static Map<R, List<I>> /* a
      b */ invoicesGroupedByRegion(
        List<I> invoices,
        Function<I, R> regionOf
      ) {}

      <T extends Comparable<T>> /* a
      b */ C(
        T first,
        T second,
        T third,
        T fourth,
        T fifth
      ) {}

      Map<String, List<Integer>> /* a
      b */ countsByRegion =
        computeCountsByRegion(today);
    }
    ");
}

#[test]
fn a_wrapped_method_header_keeps_its_existing_break() {
    let source = "class Orders {\n\
                  static <T> /* a\n b */ void /* c */ shouldRejectAnOrderWithoutACustomer() {}\n\
                  static <T> /* d\n e */ Order /* f */ shouldRequireACustomerForEveryOrder() {}\n\
                  static <T> /* a\n b */ Map< /* key type */ String, RetailOrder>\n\
                  /* n */ findOrderForARegisteredCustomer() throws IOException {}\n\
                  }";
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_line_comment_after_broken_method_type_parameters_keeps_the_name_indent() {
    let source = "class Orders {
  static <T extends Comparable<T>, R> /* a
 b */ // c
  void /* d */ find() {}
  static <T extends Comparable<T>, R> /* e
 f */ // g
  Map<String, List<R>> /* h */ findAll() { return null; }
  public static <T extends Comparable<T>, R> /* i */ // j
  void save(List<Order> orders, /* k */ int count) { // l
  }
}";
    for javadoc in [None, Some(JavadocOptions::default())] {
        let options = Options {
            line_width: line_width(30),
            indent_width: indent_width(2),
            javadoc,
            ..Options::default()
        };
        let formatted = format_stable_with_options(source, &options);
        assert!(formatted.contains("// c\n      void /* d */ find() {}"));
        assert!(
            formatted.contains("// g\n      Map<String, List<R>>\n          /* h */ findAll()")
        );
        assert!(formatted.contains("> /* i */ void save( // j\n"));
    }
}

/// Comments ending a return type's line with a block comment stay there while
/// the line fits, and otherwise move past the break before the name.
#[test]
fn block_comments_ending_the_return_type_line_move_past_the_break() {
    let source = "class C { public CustomerInvoiceListing /* a long comment */\n\
                  invoicesForRegion(Region region) { return null; } \
                  public Map<Customer, List<Invoice>> /* a comment */\n\
                  invoicesForRegion(Region region) { return null; } \
                  public CustomerInvoiceListing /* a long comment */ // d\n\
                  invoicesForRegion(Region region) { return null; } \
                  public CustomerInvoice /* c */\n\
                  invoicesForRegion(Region region) { return null; } }";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      public CustomerInvoiceListing
          /* a long comment */ invoicesForRegion(
            Region region
          ) {
        return null;
      }

      public Map<Customer, List<Invoice>>
          /* a comment */ invoicesForRegion(
            Region region
          ) {
        return null;
      }

      public CustomerInvoiceListing
          /* a long comment */ // d
          invoicesForRegion(Region region) {
        return null;
      }

      public CustomerInvoice /* c */
          invoicesForRegion(Region region) {
        return null;
      }
    }
    ");
}

/// A comment that moves a generic method's name breaks the header after the
/// type parameters first.
#[test]
fn comments_that_move_a_method_name_break_after_the_type_parameters() {
    let source = "class C { <T> LongTypeName<T> /* n */ longMethodName(T value) { return null; } \
                  <T> T // n\nm() { return null; } }";
    let options =
        Options { line_width: line_width(40), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    class C {
      <T>
          LongTypeName<T>
              /* n */ longMethodName(
                T value
              ) {
        return null;
      }

      <T>
          T // n
              m() {
        return null;
      }
    }
    ");
}

/// A comment that ends a line inside a generic method's return type breaks the
/// header after the type parameters first, as when the comment first ends up
/// on a line of its own.
#[test]
fn comments_that_break_a_return_type_break_after_the_type_parameters() {
    let source = "interface C {
<R extends Region, I extends Invoice> Map< /**  x */
R, List<Map.Entry<I, Customer>>> entries(List<I> all);
<R, I> Map< // r
R, I> pairs(List<I> all);
<T> List</* a
 * b */ T> items();
<T> List<int[ /** x */ /* c */ ]> arrays();
}";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    interface C {
      <R extends Region, I extends Invoice>
          Map<
            /**  x */
            R,
            List<Map.Entry<I, Customer>>
          > entries(List<I> all);

      <R, I>
          Map< // r
            R,
            I
          > pairs(List<I> all);

      <T>
          List<
            /* a
             * b */ T
          > items();

      <T>
          List<
            int[
              /** x */
              /* c */
            ]
          > arrays();
    }
    ");
}

/// A comment that starts a line inside a generic method's return type but
/// joins the code around it leaves the header on one line.
#[test]
fn comments_that_join_a_return_type_keep_it_after_the_type_parameters() {
    let source = "interface C {
<R, I> Map.
/* c */ Entry<R, I> entry();
<T> List<T[
/* c */ ]> rows();
}";
    let options =
        Options { line_width: line_width(50), indent_width: indent_width(2), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @"
    interface C {
      <R, I> Map./* c */ Entry<R, I> entry();

      <T> List<T[/* c */]> rows();
    }
    ");
}

#[test]
fn clause_after_a_split_list_stays_on_the_closing_paren_line() {
    let source = "class C { Invoice createInvoice(Customer customer, List<Item> items, \
                  Discount discount) throws IOException {} \
                  OrderService(Customer customer, List<Item> items) \
                  throws IOException, TimeoutException {} \
                  C(Customer customer, List<Item> items, Discount discount) throws IOException {} \
                  void read(Customer customer, List<Item> items, Discount discount) \
                  throws IOException, TimeoutException, InterruptedException {} }\n\
                  record Invoice(Customer customer, List<Item> items) \
                  implements Document, Serializable {}\n\
                  record Line(Item item, int quantity, Discount discount) implements Document {}";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      Invoice createInvoice(
        Customer customer,
        List<Item> items,
        Discount discount
      ) throws IOException {}

      OrderService(
        Customer customer,
        List<Item> items
      ) throws IOException, TimeoutException {}

      C(
        Customer customer,
        List<Item> items,
        Discount discount
      ) throws IOException {}

      void read(
        Customer customer,
        List<Item> items,
        Discount discount
      ) throws IOException,
          TimeoutException,
          InterruptedException {}
    }

    record Invoice(
      Customer customer,
      List<Item> items
    ) implements Document, Serializable {}

    record Line(
      Item item,
      int quantity,
      Discount discount
    ) implements Document {}
    ");
    let source = "record R(Customer customer, List<Item> items, Discount discount) \
                  implements Document, Serializable, Comparable<R> {}";
    let options = Options { indent_width: indent_width(4), ..options };
    assert_snapshot!(fmt_with_options(source, &options), @"
    record R(
        Customer customer,
        List<Item> items,
        Discount discount
    ) implements Document,
            Serializable,
            Comparable<R> {}
    ");
}

#[test]
fn clause_after_broken_empty_parentheses_stays_on_the_closing_paren_line() {
    let source = "class C {
  void close( // idempotent
  ) throws IOException {}

  void flush /// Writes the pending lines.
  () throws IOException {}

  C(/* filled in by the builder the processor writes */) throws IOException {}

  void reset() throws IOException {}

  Object read() throws UnsupportedEncodingException {}
}

record Empty( // no components yet
) implements Document {}
";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class C {
      void close( // idempotent
      ) throws IOException {}

      void flush( /// Writes the pending lines.
      ) throws IOException {}

      C(
        /* filled in by the builder the processor writes */
      ) throws IOException {}

      void reset() throws IOException {}

      Object read()
          throws UnsupportedEncodingException {}
    }

    record Empty( // no components yet
    ) implements Document {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comments_before_a_declared_list_stay_before_its_delimiter() {
    let source = "record R<T> /* d */ (int x) {} record S /* e */ () {} \
                  class Y { Y /* f */ (int t) {} <T> void /* g */ m /* h */ (T t) {} \
                  void n /* i */ (/* j */) {} } @interface A { int value /* k */ (); }";
    assert_snapshot!(fmt(source), @"
    record R<T> /* d */(int x) {}

    record S /* e */() {}

    class Y {
      Y /* f */(int t) {}

      <T> void /* g */ m /* h */(T t) {}

      void n /* i */(/* j */) {}
    }

    @interface A {
      int value /* k */();
    }
    ");
}

#[test]
fn declaration_name_comments_follow_the_opening_bracket_rules() {
    let source = "class Audit { class Box // one per order\n<T> {} }\n\
                  class Stock { record Point // a point on the grid\n(int x, int y) {} }";
    let expected = "class Audit {\n  class Box // one per order\n      <T> {}\n}\n\n\
                    class Stock {\n  record Point( // a point on the grid\n    int x,\n    int y\n  ) {}\n}\n";
    for javadoc in [None, Some(JavadocOptions::default())] {
        let options = Options { javadoc, ..Options::default() };
        assert_eq!(format_stable_with_options(source, &options), expected);
    }
}

#[test]
fn own_line_comments_move_inside_declared_parentheses() {
    let source = "record R\n// b\n(int x) {}\nclass Z { Z\n/* d */\n() {} }";
    assert_snapshot!(fmt(source), @"
    record R(
      // b
      int x
    ) {}

    class Z {
      Z(
        /* d */
      ) {}
    }
    ");
}

#[test]
fn line_comments_after_a_method_name_move_inside_the_list() {
    let source = "class Z { void m // c\n(int a) {} abstract void n /* d */ // e\n(); \
                  void o /// f\n(int a) {} Z() {} }";
    assert_snapshot!(fmt(source), @"
    class Z {
      void m( // c
        int a
      ) {}

      abstract void n /* d */( // e
      );

      void o( /// f
        int a
      ) {}

      Z() {}
    }
    ");
    check_contract_at_widths_and_modes(source);
}

/// The comment after the type parameters still reaches the body brace.
#[test]
fn method_type_parameter_and_name_comments_end_different_lines() {
    let source = "class Z { void m // c\n(int a) { f(); } <U> // r\nU last(U v) { return v; } }";
    assert_snapshot!(fmt(source), @"
    class Z {
      void m( // c
        int a
      ) {
        f();
      }

      <U> U last(U v) { // r
        return v;
      }
    }
    ");
}

#[test]
fn generic_header_comments_can_ride_past_a_parameter_list_that_breaks_after_its_opener() {
    let source = "class Box { <T> // before\nBox( /* block */ // inside\n) {} \
                  <T> // before\nvoid run( /* block */ // inside\n) {} }";
    check_contract_at_widths_and_modes(source);
}

#[test]
fn generic_header_comments_leave_room_for_an_exact_width_type_parameter_list() {
    for name in ["Box", "void run"] {
        let source = format!(
            "class Box {{ <T extends Comparable<T>, R> /* first\n second */ // header\n\
             {name}( // inside\n) {{}} int next; }}"
        );
        for width in [29, 30, 31] {
            for javadoc in [None, Some(JavadocOptions::default())] {
                let options =
                    Options { line_width: line_width(width), javadoc, ..Options::default() };
                let output = format_stable_with_options(&source, &options);
                assert_eq!(output.contains("  <T extends Comparable<T>, R>\n"), width >= 30);
            }
        }
    }
}

#[test]
fn line_comments_after_broken_method_type_parameters_do_not_join_parameter_comments() {
    for (block, inside) in
        [("", "// inside"), (" /* first\n second */", "// inside"), ("", "/// Inside.")]
    {
        let source = format!(
            "class Box {{ <T extends Comparable<T>, R>{block} // header\n\
             void run( {inside}\n) {{}} }}"
        );
        for width in [29, 30, 31] {
            for javadoc in [None, Some(JavadocOptions::default())] {
                let options =
                    Options { line_width: line_width(width), javadoc, ..Options::default() };
                let output = format_stable_with_options(&source, &options);
                assert!(output.contains("// header\n"), "{output}");
                assert!(output.contains(&format!("( {inside}\n")), "{output}");
            }
        }
    }
}

#[test]
fn generic_method_continuations_keep_opening_line_comments_separate() {
    let source = "class Box {
        <T extends Comparable<T>, R> // header
        Item run( /// Inside.
        ) {}

        <T extends Comparable<T>, R> // header
        void reset // inside
        () {}

        <T extends Comparable<T>, R> // header
        Items thisIsAVeryLongMethodName( // already separate
        ) {}
    }";
    for width in [28, 29, 30, 31] {
        for javadoc in [None, Some(JavadocOptions::default())] {
            let options = Options { line_width: line_width(width), javadoc, ..Options::default() };
            let output = format_stable_with_options(source, &options);
            assert!(output.contains("run( /// Inside.\n"), "{output}");
            assert!(output.contains("reset( // inside\n"), "{output}");
            if width < 30 {
                assert!(
                    output.contains("> Items // header\n      thisIsAVeryLongMethodName("),
                    "{output}"
                );
            }
        }
    }
    check_contract_at_widths_and_modes(source);
}

#[test]
fn generic_method_return_type_comments_stay_separate() {
    let source = "class Box {
        <T extends Comparable<T>, R> // header
        LongType // result
        reset() {}

        <T extends Comparable<T>, R> // header
        LongType // result
        run( // inside
        ) {}
    }";
    for width in [28, 29, 30, 31] {
        for javadoc in [None, Some(JavadocOptions::default())] {
            let options = Options { line_width: line_width(width), javadoc, ..Options::default() };
            let output = format_stable_with_options(source, &options);
            let type_parameters = if width < 30 { "  >" } else { "  <T extends Comparable<T>, R>" };
            let prefix = format!("{type_parameters} // header\n      LongType // result\n");
            assert!(output.contains(&format!("{prefix}          reset() {{}}")), "{output}");
            assert!(output.contains(&format!("{prefix}          run( // inside\n")), "{output}");
        }
    }
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_commented_return_type_keeps_the_generic_header_comment_outside_its_arguments() {
    let source = "class Box { <T extends Comparable<T>, R> // header\n\
                  Item<T /* block */> run( // inside\n) {} }";
    for javadoc in [None, Some(JavadocOptions::default())] {
        let options = Options { line_width: line_width(29), javadoc, ..Options::default() };
        let output = format_stable_with_options(source, &options);
        assert!(output.contains("> // header\n"), "{output}");
        assert!(output.contains("Item<T /* block */>\n"), "{output}");
        assert!(output.contains("run( // inside\n"), "{output}");
    }
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_block_comment_before_the_generic_header_comment_keeps_the_return_type_whole() {
    let source = "class Box { <T extends Comparable<T>, R> /* middle */ // header\n\
                  Item<T> run( // inside\n) {} }";
    for javadoc in [None, Some(JavadocOptions::default())] {
        let options = Options { line_width: line_width(29), javadoc, ..Options::default() };
        let output = format_stable_with_options(source, &options);
        assert!(output.contains("> /* middle */ Item<T> // header\n"), "{output}");
        assert!(output.contains("run( // inside\n"), "{output}");
    }
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_line_comment_after_a_parameter_can_follow_a_commented_generic_header() {
    let source = "class Box { <T extends Comparable<T>, R> // header\n\
                  void run(int value // inside\n) {} }";
    let options = Options { line_width: line_width(29), ..Options::default() };
    let output = format_stable_with_options(source, &options);
    assert!(output.contains("> void run( // header\n    int value // inside\n"), "{output}");
}

#[test]
fn documentation_after_method_type_parameters_stays_before_the_return_type() {
    let source = "class Box { <T> /// Before the return type.\nvoid run( /* first */ // second\n) {} \
                  <T> /// Before the return type.\nvoid reset() {} int next; }";
    assert_snapshot!(fmt(source), @"
    class Box {
      <T> /// Before the return type.
          void run(
            /* first */
            // second
          ) {}

      <T> /// Before the return type.
          void reset() {}

      int next;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comments_before_the_body_brace_stay_after_the_commented_parameter_list() {
    let source = "class Z { int d // c\n() /* b */ { return 0; } \
                  <T> Z // e\n() /* f */ /* g */ {} \
                  int h // i\n()[] /** j */ { return null; } \
                  int k // l\n() /** m */ { class L {} return 0; } }";
    let javadoc = Options { javadoc: Some(JavadocOptions::default()), ..Options::default() };
    assert_eq!(fmt_with_options(source, &javadoc), fmt(source));
    assert_snapshot!(fmt(source), @"
    class Z {
      int d( // c
      ) /* b */ {
        return 0;
      }

      <T> Z( // e
      ) /* f */ /* g */ {}

      int h( // i
      )[] /** j */ {
        return null;
      }

      int k( // l
      ) /** m */ {
        class L {}
        return 0;
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comments_before_type_parameters_stay_before_the_opener() {
    let source = "class X // a\n<T> {}\nclass Y\n// b\n<T> {}\nclass Z /* c */ <T> {}\n\
                  interface I /* d */ /* e */ <T> extends J {}\nrecord R /* f */ <T>(int x) {}";
    assert_snapshot!(fmt(source), @"
    class X // a
        <T> {}

    class Y
        // b
        <T> {}

    class Z /* c */<T> {}

    interface I /* d */ /* e */<T> extends J {}

    record R /* f */<T>(int x) {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn own_line_documentation_comments_stay_before_type_parameters() {
    let source = "class A\n/** a */\n/* b\n c */\n<T> {\n  int x;\n}\n\
                  interface I\n/// a\n/* b */\n<T> extends J {\n  int x();\n}\n\
                  class B // c\n/// d\n<T> {\n  int x;\n}\n\
                  class C /// e\n/// f\n<T> {\n  int x;\n}";
    assert_snapshot!(fmt(source), @"
    class A
        /** a */
        /* b
     c */
        <T> {
      int x;
    }

    interface I
        /// a
        /* b */
        <T> extends J {
      int x();
    }

    class B // c
        /// d
        <T> {
      int x;
    }

    class C /// e
        /// f
        <T> {
      int x;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn block_comments_ending_the_line_before_type_parameters_trail_the_name() {
    let source = "class A /* c */\n<T> {}\nrecord R /* c */\n<T>(T t) {}\n\
                  class K /** d */ /* b */\n<T extends B> {\n  int x;\n}";
    assert_snapshot!(fmt(source), @"
    class A /* c */<T> {}

    record R /* c */<T>(T t) {}

    class K /** d */ /* b */<T extends B> {
      int x;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn block_and_line_comments_stay_together_before_type_parameters() {
    let source = "class R /* a */ // b\n<T> {}";
    assert_snapshot!(fmt(source), @"
    class R /* a */ // b
        <T> {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn line_comments_after_type_bodies_leave_fitting_clauses_on_the_line() {
    let source = "class X<T> extends Y {} // a\nclass Z extends Y {} // b\n\
                  class W<T> implements Y {} // c\ninterface I extends J {} /* d */";
    assert_snapshot!(fmt(source), @"
    class X<T> extends Y {} // a

    class Z extends Y {} // b

    class W<T> implements Y {} // c

    interface I extends J {} /* d */
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn line_comments_in_type_headers_break_before_the_clauses() {
    let source = "class X // a\n<T> extends Y implements A, B {}\n\
                  class K<T> // b\nextends Y implements A, B { int x; }\n\
                  class D /// c\nextends E { int x; }\n\
                  class G extends // d\nE {}\n\
                  interface I // e\n<T> extends J { int N = 0; }\n\
                  enum Kind // f\nimplements J { A }";
    assert_snapshot!(fmt(source), @"
    class X // a
        <T>
        extends Y implements A, B {}

    class K<T> // b
        extends Y implements A, B {
      int x;
    }

    class D /// c
        extends E {
      int x;
    }

    class G
        extends // d
        E {}

    interface I // e
        <T>
        extends J {
      int N = 0;
    }

    enum Kind // f
        implements J {
      A,
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_line_comment_after_split_type_parameters_leaves_the_clauses_in_place() {
    let source = "class Shelf<LongParameterNameOne, LongParameterNameTwo>\n\
                  extends Base implements Marker, Closeable permits Bookcase, Cupboard {}\n\
                  class Shelf<LongParameterNameOne, LongParameterNameTwo> // why\n\
                  extends Base implements Marker, Closeable permits Bookcase, Cupboard {}";
    let options = Options { line_width: line_width(50), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    class Shelf<
            LongParameterNameOne,
            LongParameterNameTwo>
        extends Base implements Marker, Closeable
        permits Bookcase, Cupboard {}

    class Shelf<
            LongParameterNameOne,
            LongParameterNameTwo> // why
        extends Base implements Marker, Closeable
        permits Bookcase, Cupboard {}
    ");
}

#[test]
fn line_comment_stays_before_breaking_type_parameters() {
    let source = "class K // c\n<T extends A & B, U> extends C {}";
    assert_snapshot!(fmt(source), @"
    class K // c
        <T extends A & B, U>
        extends C {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_line_comment_before_type_parameters_stays_on_the_name_line() {
    let source = "class K // e\n<T> {\n  int x;\n}\nclass L // f\n<T> { /* g */ }\n\
                  interface ReadOnlyCachedRepository // h\n<T> { /* i */ }\n\
                  class M /// documents nothing\n<T> { { init(); } }\n\
                  class N /// would document x\n<T> { int x; }";
    assert_snapshot!(fmt(source), @"
    class K // e
        <T> {
      int x;
    }

    class L // f
        <T> {
      /* g */
    }

    interface ReadOnlyCachedRepository // h
        <T> {
      /* i */
    }

    class M /// documents nothing
        <T> {
      {
        init();
      }
    }

    class N /// would document x
        <T> {
      int x;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comments_before_type_parameters_and_inside_a_clause_keep_their_order() {
    let source = "class C // head\n<T> extends /* first\n * second */ // inheritance\n\
                  S implements I { int count; }";
    assert_snapshot!(fmt(source), @"
    class C // head
        <T>
        extends /* first
                 * second */ // inheritance
        S
        implements I {
      int count;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

/// A documentation run moves together into the parameter list or stays
/// before the declaration's type parameters.
#[test]
fn documentation_comments_after_a_declaration_name_keep_their_owner() {
    let source = r"abstract class Order {
  Order /// q
  () {}

  <V> /// q
  Order(V first) {}

  abstract <T> T p /// q
  /// r
  (T first, T second);

  interface Box /// c
  /* d */ <T> extends Base {}

  class Line // c
  <T> {}
}";
    assert_snapshot!(fmt(source), @"
    abstract class Order {
      Order( /// q
      ) {}

      <V> /// q
          Order(V first) {}

      abstract <T> T p( /// q
        /// r
        T first,
        T second
      );

      interface Box /// c
          /* d */ <T>
          extends Base {}

      class Line // c
          <T> {}
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn documentation_comments_after_an_annotation_element_name_keep_their_owner() {
    let source = r"@interface A {
  int value /// q
  ();

  int other /// r
  () default 1;

  int line // s
  ();

  int block /* t */
  ();
}";
    assert_snapshot!(fmt(source), @"
    @interface A {
      int value( /// q
      );

      int other( /// r
      ) default 1;

      int line( // s
      );

      int block /* t */();
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn an_element_name_line_comment_goes_where_a_method_name_comment_goes() {
    let members = "int a // q\n(); int b // q\n(); // r\n int c // q\n(); /* r */\n \
                   int[] d // q\n()[]; int e // q\n(); /// r\nint f();";
    let element = fmt(&format!("@interface A {{ {members} }}"));
    assert_eq!(element, format!("@{}", fmt(&format!("interface A {{ {members} }}"))));
    let source = "@interface A { int a // q\n() default 1; int b // q\n() default 1; // r\n\
                  int c // q\n() default 1; /* r */\nint d(); }";
    assert_snapshot!(fmt(source), @"
    @interface A {
      int a( // q
      ) default 1;

      int b( // q
      ) default 1; // r

      int c( // q
      ) default 1; /* r */

      int d();
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comments_before_default_stay_after_the_commented_parameter_list() {
    let source = "@interface A { int a // q\n() /* b */ default 1; \
                  int[] c // q\n()[] /** d */ default {}; \
                  int e // q\n() /* f */ default /* g */ 1; }";
    assert_snapshot!(fmt(source), @"
    @interface A {
      int a( // q
      ) /* b */ default 1;

      int[] c( // q
      )[] /** d */ default {};

      int e( // q
      ) /* f */ default /* g */ 1;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

/// Block comments before a semicolon move behind it even when a comment
/// breaks the parameter list.
#[test]
fn comments_before_the_semicolon_can_move_after_a_commented_parameter_list() {
    let members = "int a // q\n() /* b */;\nint z(); \
                   int[] c // q\n()[] /* d */; /* e */\nint y(); \
                   int f // q\n() /* g */; /* h */";
    let written_after = "int a // q\n(); /* b */\nint z(); \
                         int[] c // q\n()[]; /* d */ /* e */\nint y(); \
                         int f // q\n(); /* g */ /* h */";
    for kind in ["interface", "@interface"] {
        let source = format!("{kind} A {{ {members} }}");
        assert_eq!(fmt(&source), fmt(&format!("{kind} A {{ {written_after} }}")));
        check_contract_at_widths_and_modes(&source);
    }
    let source = "@interface A { int a // q\n() default 1 /* b */;\nint z(); }";
    assert_snapshot!(fmt(source), @"
    @interface A {
      int a( // q
      ) default 1; /* b */

      int z();
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comment_before_record_type_parameters_respects_the_component_break() {
    let source = "record Sample // note\n<T>(T firstLongName, T anotherLongName, T thirdLongName) \
                  implements I { int value() { return 0; } }";
    let options = Options { line_width: line_width(40), ..Options::default() };
    assert_snapshot!(fmt_with_options(source, &options), @"
    record Sample // note
        <T>(
          T firstLongName,
          T anotherLongName,
          T thirdLongName
        ) implements I {
      int value() {
        return 0;
      }
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn documentation_comments_before_type_parameters_keep_their_owner() {
    let source = "class K /// e\n<T> {\n  int x;\n}\nrecord R /// f\n<T>(int x) {}\n\
                  interface I\n/// g\n<T> {}\nclass L {}";
    assert_snapshot!(fmt(source), @"
    class K /// e
        <T> {
      int x;
    }

    record R /// f
        <T>(int x) {}

    interface I
        /// g
        <T> {}

    class L {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn documentation_comments_glued_to_a_name_keep_their_owner() {
    let source = "class K///e\n<T> {\n  int x;\n}\ninterface I///g\n<T> {}";
    assert_snapshot!(fmt(source), @"
    class K ///e
        <T> {
      int x;
    }

    interface I ///g
        <T> {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn a_documentation_comment_in_an_empty_type_header_does_not_document_the_next_member() {
    let source = "class Outer { class K /// e\n<T> {} int y; }";
    assert_snapshot!(fmt(source), @"
    class Outer {
      class K /// e
          <T> {}

      int y;
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn documentation_in_wrapped_type_headers_preserves_the_comment_run() {
    for source in [
        "class K /// doc\n<T extends A & B, U> extends C { int x; }",
        "class K /** doc */ // note\n<T> extends C implements I, J {}",
        "class K /// doc  \n/// another\n<T> extends C { int x; }",
    ] {
        for width in [16, 24, 40] {
            for javadoc in [None, Some(JavadocOptions::default())] {
                let options =
                    Options { line_width: line_width(width), javadoc, ..Options::default() };
                assert!(format_stable_with_options(source, &options).contains("doc"));
            }
        }
    }
}

#[test]
fn enum_constant_block_comments_stay_before_parens_and_line_comments_move_inside() {
    let source = "enum E { A /* a */ (1), B /* b */ (), C // c\n(3) { }; E() {} E(int x) {} }";
    assert_snapshot!(fmt(source), @"
    enum E {
      A /* a */(1),
      B /* b */(),
      C( // c
        3
      ) {};

      E() {}

      E(int x) {}
    }
    ");
}

#[test]
fn empty_enum_arguments_keep_comments_inside() {
    assert_snapshot!(fmt("enum E { UNIT(/* c */), B }"), @"
    enum E {
      UNIT(/* c */),
      B,
    }
    ");
}

#[test]
fn empty_enum_arguments_keep_comments_after_the_closer_outside() {
    for source in [
        "enum E { UNIT /* before */ (/* inside */) /* after */, B }",
        r"enum E { UNIT /* before */ \u0028/* inside */\uu0029 /* after */, B }",
    ] {
        insta::allow_duplicates! { assert_snapshot!(fmt(source), @"
        enum E {
          UNIT /* before */(/* inside */) /* after */,
          B,
        }
        "); }
    }
}

#[test]
fn empty_enum_arguments_keep_comments_before_a_body_inside() {
    for source in
        ["enum E { UNIT(/* inside */) {}, B }", r"enum E { UNIT\u0028/* inside */\u0029 {}, B }"]
    {
        insta::allow_duplicates! { assert_snapshot!(fmt(source), @"
        enum E {
          UNIT(/* inside */) {},
          B,
        }
        "); }
    }
}

#[test]
fn enum_constants_take_a_trailing_comma_only_before_the_closing_brace() {
    let source = "enum Region { NORTH, SOUTH }
enum Status { PAID, DUE; Status() {} }
enum Mode { ON, OFF,; Mode() {} }";
    assert_snapshot!(fmt(source), @"
    enum Region {
      NORTH,
      SOUTH,
    }

    enum Status {
      PAID,
      DUE;

      Status() {}
    }

    enum Mode {
      ON,
      OFF;

      Mode() {}
    }
    ");
}

#[test]
fn enum_body_comma_without_constants_is_omitted() {
    let source = "enum Empty { , } enum Marker { ,; } enum Utility { ,; int x; }";
    assert_snapshot!(fmt(source), @"
    enum Empty {}

    enum Marker {
      ;
    }

    enum Utility {
      ;

      int x;
    }
    ");
}

#[test]
fn comments_around_empty_enum_body_commas_stay_in_place() {
    for source in [
        "enum E { /* before */ , /* after */ }",
        "enum E { // before\n, // after\n}",
        "enum E { /* before */ , /* after */ ; int x; }",
        "enum E { // before\n, // after\n; int x; }",
        "enum E { ,; // field\nint x; }",
    ] {
        check_formatter_contract(source).expect("empty enum body comments must verify");
    }
}

#[test]
fn enum_constant_name_comments_move_inside_parentheses() {
    let source = "enum Color { RED // primary\n(1), BLUE\n// secondary\n(2); }";
    assert_snapshot!(fmt(source), @"
    enum Color {
      RED( // primary
        1
      ),
      BLUE(
        // secondary
        2
      );
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn enum_constant_body_boundary_comments_stay_outside_the_body() {
    let source = "enum E { A /* bare */ {}, B() /* empty */ {}, C(1) /* populated */ { int x; } }";
    assert_snapshot!(fmt(source), @"
    enum E {
      A /* bare */ {},
      B() /* empty */ {},
      C(1) /* populated */ {
        int x;
      },
    }
    ");
}

#[test]
fn generic_field_types_break_before_names_that_do_not_fit() {
    for source in [
        "class A { class B { Map<String, List<Section>> NAME_TO_SECTION = make(); } }",
        "class A { class B { Map<String, Section> NAME_TO_SECTION; } }",
    ] {
        for line_ending in [LineEnding::Lf, LineEnding::Crlf] {
            let options = Options { line_width: line_width(40), line_ending, ..Options::default() };
            format_stable_with_options(source, &options);
        }
    }
}

#[test]
fn type_name_breaks_keep_comments_and_dimensions() {
    let sources = [
        "class A { class B { Map<String, Section> /* type */ NAME_TO_SECTION = make(); } }",
        "class A { class B { Map<String, Section> // type\n NAME_TO_SECTION = make(); } }",
        "class A { class B { Map<String, Section>\n /* type */\n NAME_TO_SECTION; } }",
        "class A { class B { Map<String, Section> /* type\n * continued */ NAME_TO_SECTION; } }",
        "class A { class B { Map<String, List<Section>>[] NAME_TO_SECTION[][] = make(); } }",
        "class A { class B { Map<String, Section> /* type */ NAME_TO_SECTION[] /* dims */ []; } }",
        "class A { void f() { Map<String, Section>[] NAME_TO_SECTION = make(), OTHER = make(); } }",
        "class A { void f() { for (Map<String, Section> NAME_TO_SECTION = make();; ) {} } }",
    ];

    for source in sources {
        for width in [40, 100] {
            for step in [2, 4] {
                for line_ending in [LineEnding::Lf, LineEnding::Crlf] {
                    let options = Options {
                        line_width: line_width(width),
                        indent_width: indent_width(step),
                        line_ending,
                        ..Options::default()
                    };
                    format_stable_with_options(source, &options);
                }
            }
        }
    }
}

#[test]
fn erased_type_name_comments_do_not_force_a_continuation() {
    let sources = [
        "class A { class B { Map<String, List<Section>>\n /** */\n NAME_TO_SECTION; } }",
        "class A { class B { int\n /** */\n NAME_TO_SECTION = make(); } }",
        "class A { class B { Map<String, Section> /* type */\n /** */\n NAME_TO_SECTION; } }",
    ];

    for source in sources {
        for width in [40, 100] {
            for line_ending in [LineEnding::Lf, LineEnding::Crlf] {
                let options = Options {
                    line_width: line_width(width),
                    line_ending,
                    javadoc: Some(JavadocOptions::default()),
                    ..Options::default()
                };
                format_stable_with_options(source, &options);
            }
        }
    }
}

#[test]
fn comments_between_modifiers_lead_or_trail_them() {
    let source = "public /* a */ static // b\nabstract\n// c\nclass A {\n\
                  private /* d */\nfinal /* e */ int x;\n\
                  final\n/* f */ int y;\n\
                  public\n\n// g\n\nstatic void m() {} }\n\
                  final // h\nclass B {}\n\
                  final\n// i\nclass C {}\n\
                  final /* j */\nclass D {}\n\
                  final\n/* k */ class E {}\n\
                  final\n\n// l\n\nclass F {}";
    assert_snapshot!(fmt(source), @"
    public /* a */ static // b
    abstract
    // c
    class A {
      private /* d */ final /* e */ int x;
      final
      /* f */
      int y;

      public
      // g

      static void m() {}
    }

    final // h
    class B {}

    final
    // i
    class C {}

    final /* j */ class D {}

    final
    /* k */
    class E {}

    final

    // l
    class F {}
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn comments_before_the_first_varargs_annotation_lead_it() {
    let source = "class A { void a(int /* b */ @C /* d */ ... e) {} \
                  void f(int // g\n@C ... h) {} \
                  void i(int\n// j\n@C ... k) {} }";
    assert_snapshot!(fmt(source), @"
    class A {
      void a(int /* b */ @C /* d */ ... e) {}

      void f(
        int // g
        @C ... h
      ) {}

      void i(
        int
        // j
        @C ... k
      ) {}
    }
    ");
    check_contract_at_widths_and_modes(source);
}

#[test]
fn annotation_element_default_wraps_as_a_throws_clause_when_it_does_not_fit() {
    let source = r#"@interface A {
  String message() default "{org.example.validation.constraints.SomeVeryLongConstraintWithAnEvenLongerName.message}";
  String[] names() default {"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"};
  long count() default 1;
}"#;
    assert_snapshot!(fmt(source), @r#"
    @interface A {
      String message()
          default "{org.example.validation.constraints.SomeVeryLongConstraintWithAnEvenLongerName.message}";

      String[] names()
          default {"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"};

      long count() default 1;
    }
    "#);
    check_contract_at_widths_and_modes(source);
}

#[test]
fn annotation_element_default_measures_the_text_blocks_opening_line() {
    let source = r#"@interface Doc {
  String value() default """
      Text""";
}"#;
    for (text_blocks, closing) in [(false, "Text\"\"\";"), (true, "Text\\\n    \"\"\";")] {
        let options = Options { text_blocks, ..Options::default() };
        assert_eq!(
            format_stable_with_options(source, &options),
            format!("@interface Doc {{\n  String value() default \"\"\"\n    {closing}\n}}\n")
        );
    }

    let options = Options { line_width: line_width(26), ..Options::default() };
    assert_snapshot!(format_stable_with_options(source, &options), @r#"
    @interface Doc {
      String value()
          default """
            Text""";
    }
    "#);
}

#[test]
fn annotation_element_default_keeps_its_line_unless_a_comment_breaks_it() {
    let source = r#"@interface Doc {
  String[] tags() default {"""
      Text
      """};

  String name /* before
 here */() default """
      Text
      """;

  String value() /* before
 here */ default """
      Text
      """;
}"#;
    for text_blocks in [false, true] {
        let options = Options { text_blocks, ..Options::default() };
        insta::allow_duplicates! { assert_snapshot!(format_stable_with_options(source, &options), @r#"
        @interface Doc {
          String[] tags() default {
            """
            Text
            """,
          };

          String name /* before
         here */()
              default """
                Text
                """;

          String value() /* before
         here */
              default """
                Text
                """;
        }
        "#); }
    }
}

#[test]
fn text_block_defaults_keep_their_indent_after_a_commented_parameter_list() {
    let source = r#"@interface Doc {
  String value // ride
  () /* gap */ default
  /** note */ """
    Text
    """;

  String[] values // ride
  () /* gap */ default {"""
    Text
    """};
}"#;
    for width in [30, 80] {
        for text_blocks in [false, true] {
            let options =
                Options { line_width: line_width(width), text_blocks, ..Options::default() };
            insta::allow_duplicates! { assert_snapshot!(format_stable_with_options(source, &options), @r#"
            @interface Doc {
              String value( // ride
              ) /* gap */ default
              /** note */ """
                Text
                """;

              String[] values( // ride
              ) /* gap */ default {
                """
                Text
                """,
              };
            }
            "#); }
        }
    }
}

#[test]
fn type_parameter_bound_wraps_before_extends_when_it_does_not_fit() {
    let source = "class A<TypeParameterWithAnEvenLongerNameThanItNeeds extends \
                  org.example.verylongpackagename.anotherpackagename.SomeVeryLongTypeName> {\n  \
                  <TypeParameterWithAnEvenLongerNameThanItNeeds extends \
                  org.example.verylongpackagename.anotherpackagename.SomeVeryLongTypeName> void \
                  f() {}\n}";
    assert_snapshot!(fmt(source), @"
    class A<
        TypeParameterWithAnEvenLongerNameThanItNeeds
            extends org.example.verylongpackagename.anotherpackagename.SomeVeryLongTypeName> {
      <
        TypeParameterWithAnEvenLongerNameThanItNeeds
          extends org.example.verylongpackagename.anotherpackagename.SomeVeryLongTypeName
      > void f() {}
    }
    ");
    check_contract_at_widths_and_modes(source);
}
