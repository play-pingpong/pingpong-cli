//! Data files, which the command line and the desktop app read the same way

use pingpong_core::parse_rows;
use serde_json::json;

#[test]
fn reads_csv_and_json() {
    let csv = "\u{feff}id;\"a,b,c\"\r\n1;\"x;\"\"y\"\"\nz\"\r\n\r\n2\r\n";
    assert!(parse_rows(csv, false).unwrap_err().contains("a,b,c"));
    let rows = parse_rows(&csv.replace("a,b,c", "name"), false).unwrap();
    assert_eq!(
        json!(rows),
        json!([{ "id": "1", "name": "x;\"y\"\nz" }, { "id": "2", "name": "" }])
    );
    // 2.0 and 2 are the same number, as in the answer of a server
    let rows = parse_rows(r#"[{ "price": 2.0 }]"#, false).unwrap();
    assert_eq!(rows[0]["price"].to_string(), "2");
    for (text, is_json) in [
        ("a\n1,2", false),
        ("a", false),
        ("a\n\"1", false),
        ("{}", true),
    ] {
        assert!(parse_rows(text, is_json).is_err(), "{text}");
    }
}
