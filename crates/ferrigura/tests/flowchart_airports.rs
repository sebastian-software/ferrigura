//! The automatic choice of airports (`docs/diagrams/flowchart.md#connectors`), with the default
//! fonts: with `elk.connectors`, a node that steps from across the flow also visit becomes an
//! airport where that clearly pays, and a node marked `connector: false` never does.

use ferrigura::{Renderer, Value};

fn render(text: &str) -> String {
    Renderer::builder(&Value::empty_object())
        .with_all()
        .build()
        .render(text)
        .expect("renders")
}

/// A CI pipeline whose failures all lead to one notify step.
const PIPELINE: &str = "flowchart LR
  Push[Push commit] --> Lint[Lint]
  Push --> Build[Build]
  Build --> Unit[Unit tests]
  Build --> Docs[Build docs]
  Unit --> Integration[Integration tests]
  Integration --> E2E[End-to-end tests]
  Lint --> Gate{All green?}
  E2E --> Gate
  Docs --> Gate
  Gate -->|no| Notify[Notify author]
  Gate -->|yes| Package[Package]
  Package --> Sign[Sign artifacts]
  Sign --> Staging[Deploy to staging]
  Staging --> Smoke[Smoke tests]
  Smoke --> Approve{Approved?}
  Approve -->|no| Rollback[Roll back staging]
  Approve -->|yes| Canary[Canary 5%]
  Canary --> Metrics{Metrics ok?}
  Metrics -->|no| RollbackProd[Roll back canary]
  Metrics -->|yes| Prod[Full rollout]
  Prod --> Tag[Tag release]
  Tag --> Changelog[Publish changelog]
  Lint -->|fails| Notify
  Build -->|fails| Notify
  Rollback --> Notify
  RollbackProd --> Notify
  Smoke -->|fails| Notify
  Changelog --> Notify
  Notify --> Done([Done])
";

const ON: &str = "---\nconfig:\n  elk:\n    connectors: true\n---\n";

#[test]
fn the_automatic_choice_makes_a_shared_target_an_airport() {
    let svg = render(&format!("{ON}{PIPELINE}"));
    assert_eq!(svg.matches("<title>to Notify author</title>").count(), 7);
    // Without the setting, the same text draws every edge.
    assert!(!render(PIPELINE).contains("connector-exit"));
}

#[test]
fn a_node_marked_false_stays_a_road() {
    let svg = render(&format!("{ON}{PIPELINE}  Notify@{{ connector: false }}\n"));
    assert!(!svg.contains("connector-exit"));
}

#[test]
fn a_hand_mark_goes_first_and_the_setting_adds_its_own() {
    let marked = format!(
        "{ON}{PIPELINE}  Lint --> Log[(Log)]\n  Build --> Log\n  Smoke --> Log\n  Log@{{ connector: letter }}\n"
    );
    let svg = render(&marked);
    assert!(svg.contains("<title>A: to Log</title>"));
    assert!(svg.contains("<title>to Notify author</title>"));
}
