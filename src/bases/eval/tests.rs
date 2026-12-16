//! The evaluator of the expressions of a base (QUERY-048).

use super::*;
use crate::vault::Vault;

const A: &str = "---\nprice: 3\nqty: 2\ndone: true\ndue: 2026-12-10\ntags: [alpha, beta/x]\nstatus: open\nowner: Ada Lovelace\nwhen: 2026-12-01T09:30:00\nlist: [x, y, x]\n---\nSee [[B]].\n";
const B: &str = "---\nprice: 10\n---\nBody #beta\n";

/// 2026-12-01 12:00 as the clock of the tests.
fn now() -> i64 {
    parse_date("2026-12-01T12:00:00").unwrap().0
}

fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("bases-eval-{tag}"));
    std::fs::create_dir_all(d.join("Sub")).unwrap();
    for (n, t) in [("A.md", A), ("B.md", B), ("Sub/C.md", "---\nprice: 1\n---\n")] {
        crate::fsutil::write_atomic(&d.join(n), t.as_bytes()).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

fn formulas() -> Vec<(String, String)> {
    vec![("total".into(), "price * qty".into()), ("loop".into(), "formula.loop + 1".into()), ("double".into(), "formula.total * 2".into())]
}

/// Evaluate `text` for the note `A.md` and show the answer, or the error as `error: …`.
fn run(vault: &Vault, text: &str) -> String {
    let f = formulas();
    let ctx = Ctx { vault, file: Path::new("A.md"), this: Path::new("B.md"), formulas: &f, now_ms: now(), scope: Scope::All };
    match eval_text(&ctx, text) {
        Ok(v) => show(&v),
        Err(why) => format!("error: {why}"),
    }
}

// spec: QUERY-048
#[test]
fn query_048_literals_arithmetic_comparisons_and_text() {
    let (v, _d) = vault("arith");
    for (text, want) in [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("10 % 4", "2"),
        ("7 / 2", "3.5"),
        ("-3 + 5", "2"),
        ("\"a\" + 1", "a1"),
        ("2 > 1 && 1 > 2", "false"),
        ("2 > 1 || 1 > 2", "true"),
        ("!false", "true"),
        ("\"b\" > \"a\"", "true"),
        ("[1, 2] + [3]", "1, 2, 3"),
        ("null == null", "true"),
        ("1 == \"1\"", "false"),
    ] {
        assert_eq!(run(&v, text), want, "{text}");
    }
    assert!(run(&v, "1 / 0").contains("Division by zero"));
    assert!(run(&v, "1 - \"a\"").starts_with("error:"));
    assert!(run(&v, "true > 1").starts_with("error: Cannot compare"));
}

// spec: QUERY-048
#[test]
fn query_048_properties_are_typed_and_read_with_the_three_prefixes() {
    let (v, _d) = vault("props");
    for (text, want) in [
        ("price * qty", "6"),
        ("note.price + 1", "4"),
        ("note[\"price\"]", "3"),
        ("done", "true"),
        ("status == \"open\"", "true"),
        ("missing", ""),
        ("missing > 1", "false"),
        ("missing.isEmpty()", "true"),
        ("formula.total", "6"),
        ("formula.double", "12"),
        ("this.price", "10"),
        ("file.name", "A"),
        ("file.ext", "md"),
        ("file.path", "A.md"),
        ("file.folder", ""),
        ("tags.contains(\"alpha\")", "true"),
        ("file.hasTag(\"beta\")", "true"),
        ("file.hasTag(\"gamma\")", "false"),
        ("file.inFolder(\"Sub\")", "false"),
        ("file.hasProperty(\"price\")", "true"),
        ("file.hasProperty(\"nope\")", "false"),
        ("file.hasLink(\"B\")", "true"),
        ("file.asLink().asFile().name", "A"),
        ("link(\"B\").linksTo(\"A\")", "false"),
        ("file.backlinks.length", "0"),
        ("file.links.length", "1"),
        ("file.properties.keys().length", "9"),
    ] {
        assert_eq!(run(&v, text), want, "{text}");
    }
    assert!(run(&v, "formula.loop").contains("reads itself"));
    assert!(run(&v, "formula.nope").contains("no formula"));
}

// spec: QUERY-048
#[test]
fn query_048_dates_and_durations() {
    let (v, _d) = vault("dates");
    for (text, want) in [
        ("today()", "2026-12-01"),
        ("now()", "2026-12-01 12:00:00"),
        ("due > today()", "true"),
        ("due < \"2026-12-31\"", "true"),
        ("date(\"2026-01-31\") + \"1M\"", "2026-02-28"),
        ("today() + \"1w\"", "2026-12-08"),
        ("today() - \"1d\"", "2026-11-30"),
        ("(due - today()).days", "9"),
        ("(date(\"2026-03-01\") - date(\"2026-02-01\")).days", "28"),
        ("due.format(\"YYYY/MM/DD\")", "2026/12/10"),
        ("due.format(\"dddd D MMMM\")", "Thursday 10 December"),
        ("when.format(\"HH:mm\")", "09:30"),
        ("when.time()", "09:30:00"),
        ("when.date()", "2026-12-01"),
        ("when.year", "2026"),
        ("when.relative()", "2 hours ago"),
        ("(due - today()).isType(\"duration\")", "true"),
        ("duration(\"2d\") + duration(\"1d\")", "3d"),
        ("today() + duration(\"2 hours\")", "2026-12-01"),
    ] {
        assert_eq!(run(&v, text), want, "{text}");
    }
    assert!(run(&v, "date(\"soon\")").contains("no date"));
    assert!(run(&v, "today() + \"1x\"").contains("no duration"));
}

// spec: QUERY-048
#[test]
fn query_048_the_functions_of_the_page() {
    let (v, _d) = vault("fns");
    for (text, want) in [
        ("if(price > 2, \"big\", \"small\")", "big"),
        ("if(price > 5, \"big\")", ""),
        ("min(3, 1, 2)", "1"),
        ("max(3, 1, 2)", "3"),
        ("number(\"4.5\") + 1", "5.5"),
        ("list(1).length", "1"),
        ("list([1, 2]).length", "2"),
        ("link(\"B\", \"the B\")", "the B"),
        ("image(\"p.png\")", "p.png"),
        ("owner.lower()", "ada lovelace"),
        ("owner.upper()", "ADA LOVELACE"),
        ("\"ada lovelace\".title()", "Ada Lovelace"),
        ("owner.contains(\"Love\")", "true"),
        ("owner.containsAll(\"Ada\", \"Love\")", "true"),
        ("owner.containsAny(\"zzz\", \"Ada\")", "true"),
        ("owner.startsWith(\"Ada\")", "true"),
        ("owner.endsWith(\"x\")", "false"),
        ("\"  x \".trim()", "x"),
        ("owner.replace(\"Ada\", \"Grace\")", "Grace Lovelace"),
        ("owner.replace(/a/g, \"_\")", "Ad_ Lovel_ce"),
        ("\"ab\".repeat(3)", "ababab"),
        ("\"abc\".reverse()", "cba"),
        ("owner.slice(0, 3)", "Ada"),
        ("owner.slice(-8)", "Lovelace"),
        ("owner.split(\" \").length", "2"),
        ("owner.length", "12"),
        ("(-2.5).abs()", "2.5"),
        ("(2.4).ceil()", "3"),
        ("(2.6).floor()", "2"),
        ("(2.5).round()", "3"),
        ("(3.14159).round(2)", "3.14"),
        ("(3).toFixed(2)", "3.00"),
        ("list.length", "3"),
        ("list.unique().join(\"+\")", "x+y"),
        ("list.reverse().join(\"\")", "xyx"),
        ("list.sort().join(\"\")", "xxy"),
        ("list.slice(1).join(\"\")", "yx"),
        ("list.contains(\"y\")", "true"),
        ("list.containsAll(\"x\", \"y\")", "true"),
        ("list.containsAny(\"q\")", "false"),
        ("[[1, 2], [3]].flat().length", "3"),
        ("[1, 2, 3].map(value * 2).join(\",\")", "2,4,6"),
        ("[1, 2, 3, 4].filter(value % 2 == 0).join(\",\")", "2,4"),
        ("[1, 2, 3].reduce(acc + value, 0)", "6"),
        ("[1, 2, 3].map(value + index).join(\",\")", "1,3,5"),
        ("[1, 2, 6].mean()", "3"),
        ("[1, 2, 6].sum()", "9"),
        ("[3, 1, 2].median()", "2"),
        ("file.properties.values().length", "9"),
        ("/^Ada/.matches(owner)", "true"),
        ("/zz/.matches(owner)", "false"),
        ("price.toString() + \"!\"", "3!"),
        ("price.isTruthy()", "true"),
        ("price.isType(\"number\")", "true"),
        ("owner.isType(\"number\")", "false"),
        ("\"\".isEmpty()", "true"),
        ("[].isEmpty()", "true"),
    ] {
        assert_eq!(run(&v, text), want, "{text}");
    }
}

// spec: QUERY-048
#[test]
fn query_048_an_unknown_function_or_a_wrong_argument_is_an_error_not_a_panic() {
    let (v, _d) = vault("errors");
    assert!(run(&v, "frobnicate(1)").contains("frobnicate"));
    assert!(run(&v, "owner.frobnicate()").contains("frobnicate"));
    assert!(run(&v, "price.slice(1)").starts_with("error:"));
    assert!(run(&v, "owner.repeat(\"x\")").starts_with("error:"));
    assert!(run(&v, "owner.replace(/(/, \"x\")").starts_with("error:"));
    assert!(run(&v, "if()").starts_with("error:"));
    // `check` finds an unknown function without running anything
    assert!(check(&expr::parse("a && frobnicate(1)").unwrap()).unwrap_err().contains("frobnicate"));
    assert!(check(&expr::parse("a.nope()").unwrap()).is_err());
    assert!(check(&expr::parse("file.hasTag(\"a\") && owner.lower() == \"x\"").unwrap()).is_ok());
}

// spec: QUERY-048
#[test]
fn query_048_steps_and_depth_are_limited() {
    let (v, _d) = vault("limits");
    let items = (0..40).map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
    let big = format!("[{items}].map([{items}].map([{items}].map(value)))");
    assert!(run(&v, &big).contains("too many steps"), "{}", run(&v, &big));
    let mut deep = String::new();
    for _ in 0..30 {
        deep.push_str("min(1, ");
    }
    deep.push('1');
    deep.push_str(&")".repeat(30));
    assert!(run(&v, &deep).starts_with("error:") || run(&v, &deep) == "1");
    // a formula that reads itself through another stops
    let f = vec![("a".to_string(), "formula.b".to_string()), ("b".to_string(), "formula.a".to_string())];
    let ctx = Ctx { vault: &v, file: Path::new("A.md"), this: Path::new("A.md"), formulas: &f, now_ms: now(), scope: Scope::All };
    assert!(eval_text(&ctx, "formula.a").unwrap_err().contains("reads itself"));
}

// spec: QUERY-047, QUERY-048
#[test]
fn query_047_the_summaries_of_a_column() {
    let (v, _d) = vault("sums");
    let f: Vec<(String, String)> = Vec::new();
    let ctx = Ctx { vault: &v, file: Path::new("A.md"), this: Path::new("A.md"), formulas: &f, now_ms: now(), scope: Scope::All };
    let base = Base { summaries: vec![("customAverage".into(), "values.mean().round(1)".into()), ("bad".into(), "values.nope()".into())], ..Base::default() };
    let nums: Vec<Value> = [1.0, 2.0, 6.0, 3.0].iter().map(|n| Value::Num(*n)).collect();
    let sum = |name: &str, values: &[Value]| summarize(&ctx, &base, name, values).map(|v| show(&v)).unwrap_or_else(|e| format!("error: {e}"));
    for (name, want) in [("Average", "3"), ("Min", "1"), ("Max", "6"), ("Sum", "12"), ("Range", "5"), ("Median", "2.5"), ("customAverage", "3")] {
        assert_eq!(sum(name, &nums), want, "{name}");
    }
    assert_eq!(sum("Stddev", &[Value::Num(2.0), Value::Num(4.0)]), "1");
    let days = vec![Value::Str("2026-12-05".into()), Value::Date { ms: parse_date("2026-12-01").unwrap().0, time: false }, Value::Null];
    assert_eq!(sum("Earliest", &days), "2026-12-01");
    assert_eq!(sum("Latest", &days), "2026-12-05");
    let mixed = vec![Value::Bool(true), Value::Bool(false), Value::Bool(true), Value::Null, Value::Str(String::new()), Value::Str("x".into()), Value::Str("x".into())];
    assert_eq!(sum("Checked", &mixed), "2");
    assert_eq!(sum("Unchecked", &mixed), "1");
    assert_eq!(sum("Empty", &mixed), "2");
    assert_eq!(sum("Filled", &mixed), "5");
    assert_eq!(sum("Unique", &mixed), "3");
    assert_eq!(sum("Average", &[]), "");
    assert!(sum("Nope", &nums).contains("no summary"));
    assert!(sum("bad", &nums).starts_with("error:"));
}

mod property {
    use super::*;
    use crate::property_test_support;
    use proptest::prelude::*;

    thread_local! {
        static VAULT: (Vault, test_dir::TestDir) = vault("property");
    }

    /// Pieces of an expression in any order, and anything else.
    fn text() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            3 => Just("price".to_string()),
            2 => Just("file.".to_string()),
            2 => Just("formula.loop".to_string()),
            3 => Just("(".to_string()),
            3 => Just(")".to_string()),
            2 => Just(".map(".to_string()),
            2 => Just(".slice(-1, 99999999999)".to_string()),
            2 => Just(" + \"1M\"".to_string()),
            2 => Just("today()".to_string()),
            1 => Just(".repeat(99999999)".to_string()),
            1 => Just("/(a+)+$/".to_string()),
            2 => Just(" && ".to_string()),
            2 => Just(" / 0".to_string()),
            2 => "[a-zA-Z0-9_.\\[\\]\"' ]{0,8}",
            1 => "\\PC{0,12}",
        ];
        prop::collection::vec(piece, 0..16).prop_map(|p| p.concat())
    }

    proptest! {
        #![proptest_config(property_test_support::config())]
        // spec: QUERY-011, QUERY-048
        #[test]
        fn query_011_any_expression_is_answered_or_refused_and_nothing_panics(source in text()) {
            VAULT.with(|(v, _)| {
                let f = formulas();
                let ctx = Ctx { vault: v, file: Path::new("A.md"), this: Path::new("B.md"), formulas: &f, now_ms: now(), scope: Scope::All };
                if let Ok(e) = expr::parse(&source) {
                    let _ = check(&e);
                    let _ = eval(&ctx, &e);
                }
            });
        }
    }
}
