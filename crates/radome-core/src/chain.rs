//! DAG request chaining (with cycle detection) and JSON path extraction.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::CoreError;

/// Directed acyclic dependency graph for request chaining.
#[derive(Debug, Default, Clone)]
pub struct ChainGraph {
    /// Maps `request_id -> set of prerequisite request_ids`.
    dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl ChainGraph {
    /// Registers a node with no prerequisites if not already present.
    pub fn add_node(&mut self, request_id: impl Into<String>) {
        self.dependencies.entry(request_id.into()).or_default();
    }

    /// Declares that `request_id` depends on `depends_on` executing first.
    pub fn add_dependency(&mut self, request_id: impl Into<String>, depends_on: impl Into<String>) {
        let req = request_id.into();
        let dep = depends_on.into();
        self.dependencies.entry(dep.clone()).or_default();
        self.dependencies.entry(req).or_default().insert(dep);
    }

    /// Returns a deterministic topological execution order, or an error if a cycle exists.
    pub fn execution_order(&self) -> Result<Vec<String>, CoreError> {
        let mut in_degree: BTreeMap<String, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();

        for (node, deps) in &self.dependencies {
            in_degree.entry(node.clone()).or_insert(0);
            for dep in deps {
                *in_degree.entry(node.clone()).or_insert(0) += 1;
                dependents
                    .entry(dep.clone())
                    .or_default()
                    .push(node.clone());
            }
        }

        let mut queue: VecDeque<String> = in_degree
            .iter()
            .filter_map(|(k, &deg)| if deg == 0 { Some(k.clone()) } else { None })
            .collect();

        let mut order = Vec::with_capacity(self.dependencies.len());
        while let Some(curr) = queue.pop_front() {
            order.push(curr.clone());
            if let Some(next_nodes) = dependents.get(&curr) {
                for next in next_nodes {
                    if let Some(deg) = in_degree.get_mut(next) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(next.clone());
                        }
                    }
                }
            }
        }

        if order.len() != self.dependencies.len() {
            return Err(CoreError::CyclicChainDependency);
        }

        Ok(order)
    }
}

/// Extracts a value from JSON using dot/index `JSONPath` subset (e.g. `$.data.items[0].token`).
pub fn extract_json_path<'a>(
    root: &'a serde_json::Value,
    path: &str,
) -> Option<&'a serde_json::Value> {
    let trimmed = path.trim();
    let stripped = trimmed
        .strip_prefix("$.")
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed);

    if stripped.is_empty() {
        return Some(root);
    }

    let mut current = root;
    for segment in stripped.split('.') {
        if segment.is_empty() {
            continue;
        }
        if let Some(bracket_idx) = segment.find('[') {
            let key = &segment[..bracket_idx];
            if !key.is_empty() {
                current = current.get(key)?;
            }
            let mut rest = &segment[bracket_idx..];
            while let Some(after_open) = rest.strip_prefix('[') {
                let close = after_open.find(']')?;
                let idx_str = &after_open[..close];
                let arr_idx: usize = idx_str.parse().ok()?;
                current = current.get(arr_idx)?;
                rest = &after_open[close + 1..];
            }
        } else {
            current = current.get(segment)?;
        }
    }
    Some(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dag_resolves_order_and_detects_cycles() {
        let mut graph = ChainGraph::default();
        graph.add_dependency("profile", "login");
        graph.add_dependency("orders", "profile");

        let order = graph.execution_order().unwrap();
        assert_eq!(order, vec!["login", "profile", "orders"]);

        graph.add_dependency("login", "orders");
        assert!(matches!(
            graph.execution_order(),
            Err(CoreError::CyclicChainDependency)
        ));
    }

    #[test]
    fn json_path_extracts_nested_fields_and_array_indices() {
        let payload = serde_json::json!({
            "data": {
                "tokens": [
                    { "access": "tok_abc" },
                    { "access": "tok_def" }
                ]
            }
        });
        assert_eq!(
            extract_json_path(&payload, "$.data.tokens[1].access"),
            Some(&serde_json::json!("tok_def"))
        );
    }

    #[test]
    fn dag_cycle_and_stable_order() {
        let mut self_cycle = ChainGraph::default();
        self_cycle.add_dependency("a", "a");
        assert!(matches!(
            self_cycle.execution_order(),
            Err(CoreError::CyclicChainDependency)
        ));

        let mut graph = ChainGraph::default();
        graph.add_dependency("d", "b");
        graph.add_dependency("d", "c");
        graph.add_dependency("b", "a");
        graph.add_dependency("c", "a");
        let order = graph.execution_order().unwrap();
        assert_eq!(order, vec!["a", "b", "c", "d"]);

        let mut reversed = ChainGraph::default();
        reversed.add_dependency("c", "a");
        reversed.add_dependency("b", "a");
        reversed.add_dependency("d", "c");
        reversed.add_dependency("d", "b");
        assert_eq!(reversed.execution_order().unwrap(), order);
    }

    #[test]
    fn json_path_edge_cases() {
        let root = serde_json::json!({"a": {"b": [10, 20]}, "items": ["x", "y"]});
        assert_eq!(extract_json_path(&root, "$"), Some(&root));
        assert_eq!(
            extract_json_path(&root, "$.a.b[1]"),
            Some(&serde_json::json!(20))
        );
        assert_eq!(extract_json_path(&root, "$.missing"), None);
        assert_eq!(extract_json_path(&root, "$.a.b[5]"), None);
        assert_eq!(extract_json_path(&root, "$.a.b["), None);

        let root_array = serde_json::json!(["first", "second"]);
        assert_eq!(
            extract_json_path(&root_array, "$[0]"),
            Some(&serde_json::json!("first"))
        );
        assert_eq!(extract_json_path(&root_array, "$[2]"), None);
    }
}
