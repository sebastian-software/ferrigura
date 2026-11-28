// SPDX-License-Identifier: MPL-2.0

use serde::Deserialize;

use crate::{Graph, Layout, layout};

#[test]
fn measured_shapes_match_the_pinned_go_layout_through_the_public_engine() {
    #[derive(Deserialize)]
    struct Fixture {
        name: String,
        input: Graph,
        expected: Layout,
    }

    let cases: Vec<Fixture> = serde_json::from_str(include_str!("shaped-layouts.json")).unwrap();
    for case in cases {
        let actual = layout(&case.input).unwrap_or_else(|error| panic!("{}: {error:?}", case.name));
        assert_eq!(actual, case.expected, "{}", case.name);
    }
}
