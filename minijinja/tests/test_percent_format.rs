//! Python's `%` string formatting on the `%` operator (ks1's patch). The
//! expected strings come from CPython.
use minijinja::{context, Environment};

fn render(expr: &str) -> String {
    let env = Environment::new();
    env.render_str(&format!("{{{{ {} }}}}", expr), context! {})
        .unwrap_or_else(|e| panic!("{expr}: {e:#}"))
}

#[test]
fn like_cpython() {
    for (expr, want) in [
        ("\"%.2f\" % 3.14159", "3.14"),
        (
            "\"%5.1f|%-6.2f|%06.2f\" % (3.14159, 2.5, -1.25)",
            "  3.1|2.50  |-01.25",
        ),
        ("\"%d\" % 42.9", "42"),
        ("\"%+d %+d % d\" % (5, -5, 7)", "+5 -5  7"),
        ("\"%05d|%-5d|%.3d\" % (-42, 7, 5)", "-0042|7    |005"),
        (
            "\"%x %X %#x %o %#o\" % (255, 255, 255, 8, 8)",
            "ff FF 0xff 10 0o10",
        ),
        ("\"%e\" % 12345.678", "1.234568e+04"),
        ("\"%.3E\" % 0.000123", "1.230E-04"),
        (
            "\"%g %g %g %g %g\" % (0.0001, 0.00001, 123456, 1234567, 1.5)",
            "0.0001 1e-05 123456 1.23457e+06 1.5",
        ),
        ("\"%.3g|%#.3g|%g\" % (2.0, 2.0, 100.0)", "2|2.00|100"),
        ("\"%s and %s\" % (\"a\", \"b\")", "a and b"),
        ("\"%s\" % \"x\"", "x"),
        ("\"%r\" % \"it's\"", "\"it's\""),
        (
            "\"%10s|%-10s|%.2s\" % (\"ab\", \"cd\", \"efgh\")",
            "        ab|cd        |ef",
        ),
        ("\"%c%c\" % (65, \"b\")", "Ab"),
        (
            "\"%*d|%-*d|%.*f\" % (5, 1, 4, 2, 2, 3.14159)",
            "    1|2   |3.14",
        ),
        ("\"%%d %d%%\" % 50", "%d 50%"),
        (
            "\"%(x).1f %(name)s\" % {\"x\": 2.25, \"name\": \"T0\"}",
            "2.2 T0",
        ),
        ("\"%s\" % True", "True"),
        ("\"%s\" % None", "None"),
        ("\"%.1f\" % 0.25", "0.2"),
        ("\"%.0f %.0f\" % (0.5, 1.5)", "0 2"),
        ("\"%d\" % True", "1"),
        ("\"%s\" % [1, 2]", "[1, 2]"),
        ("\"X%.3f Y%.3f\" % (10, 20.5)", "X10.000 Y20.500"),
    ] {
        assert_eq!(render(expr), want, "{expr}");
    }
}

#[test]
fn values_from_the_context() {
    let env = Environment::new();
    let out = env
        .render_str(
            "{{ fmt % (x, y) }}|{{ '%f %f' % (inf, -inf) }}",
            context! { fmt => "X%.3f Y%.3f", x => 1.5, y => 2, inf => f64::INFINITY },
        )
        .unwrap();
    assert_eq!(out, "X1.500 Y2.000|inf -inf");
}

#[test]
fn python_errors() {
    let env = Environment::new();
    let err = |e: &str| {
        env.render_str(&format!("{{{{ {} }}}}", e), context! {})
            .unwrap_err()
            .to_string()
    };
    assert!(err("'%d %d' % (1,)").contains("not enough arguments"));
    assert!(err("'%d' % (1, 2)").contains("not all arguments converted"));
    assert!(err("'%d' % 'x'").contains("a real number is required"));
    assert!(err("'%(a)s' % {'b': 1}").contains("missing"));
    assert!(err("'%y' % 1").contains("unsupported format character"));
}

#[test]
fn numbers_keep_their_modulo() {
    assert_eq!(render("7 % 3"), "1");
    assert_eq!(render("7.5 % 2"), "1.5");
    assert_eq!(render("-7 % 3"), "2");
}
