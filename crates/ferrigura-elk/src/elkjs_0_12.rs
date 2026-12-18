//! The elkjs 0.12 behavior used by the Mermaid renderer. The original entry points
//! continue to run the elkjs 0.9.3 corpus.

use std::cell::Cell;

use crate::{Layout, LayoutError, json::JsonNode};

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn active() -> bool {
    ACTIVE.get()
}

// A layout runs synchronously on one thread, like the placement hook. Keep the choice
// outside graph properties so that neither input JSON nor subgraph options can set it.
fn run<T>(layout: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0);
        }
    }
    let _restore = Restore(ACTIVE.replace(true));
    layout()
}

/// Like [`crate::layout`], with the elkjs 0.12 changes.
pub fn layout(graph: &JsonNode, logging: bool) -> Result<Layout, LayoutError> {
    run(|| crate::layout(graph, logging))
}

/// Like [`crate::layout_owned`], with the elkjs 0.12 changes.
pub fn layout_owned(graph: JsonNode, logging: bool) -> Result<Layout, LayoutError> {
    run(|| crate::layout_owned(graph, logging))
}

/// Like [`crate::layout_graph_owned`], with the elkjs 0.12 changes.
///
/// # Errors
///
/// Returns an error if the graph cannot be imported or laid out.
pub fn layout_graph_owned(graph: JsonNode) -> Result<JsonNode, LayoutError> {
    run(|| crate::layout_graph_owned(graph))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_choice_is_local_to_the_layout() {
        assert!(!active());
        run(|| {
            assert!(active());
            run(|| assert!(active()));
            assert!(active());
            assert!(!std::thread::spawn(active).join().unwrap());
        });
        assert!(!active());
        let _ = std::panic::catch_unwind(|| run(|| panic!("layout aborted")));
        assert!(!active());
    }
}
