//! A node's pin for the TALA engine (Mermaid 13, D784): `A@{ x: 40, y: 120 }` in the shape data,
//! kept in the vertex's layout metadata when both are integers of at most 1e9 either way.

use ferrigura_model::value::Value;
use ferrigura_syntax::flowchart::parse;

/// The `x` and `y` of the layout metadata of the vertex `id`.
fn pin(text: &str, id: &str) -> (Option<Value>, Option<Value>) {
    let diagram = parse(text).expect("parses");
    let vertex = diagram
        .vertices
        .iter()
        .find(|vertex| vertex.id == id)
        .expect("the vertex");
    (
        vertex.layout_metadata.get("x").cloned(),
        vertex.layout_metadata.get("y").cloned(),
    )
}

#[test]
fn a_pin_is_two_integers() {
    assert_eq!(
        pin("flowchart LR\n  A@{ x: -40, y: 120 }\n", "A"),
        (Some(Value::Number(-40.0)), Some(Value::Number(120.0)))
    );
    for data in [
        "x: 40",
        "x: 1.5, y: 0",
        "x: '40', y: 0",
        "x: 2000000000, y: 0",
        "x: .inf, y: 0",
    ] {
        let text = format!("flowchart LR\n  A@{{ {data} }}\n");
        assert_eq!(pin(&text, "A"), (None, None), "{data}");
    }
}
