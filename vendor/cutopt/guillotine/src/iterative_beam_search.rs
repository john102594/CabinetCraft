//! Port of `treesearchsolver::iterative_beam_search_2`.
//!
//! The algorithm keeps two alternating queues per depth, a dominance history
//! per depth and a solution pool of the `maximum_size_of_the_solution_pool`
//! best nodes. It grows the queue size by `growth_factor` until no node is
//! pruned (proven optimal) or the maximum size is reached.

use std::collections::HashMap;
use std::time::Instant;

use crate::error::{Error, Result};
use crate::types::ItemPos;

/// Branching scheme interface used by the iterative beam search.
pub trait BeamSearchBranchingScheme {
    type Node: Clone;

    fn root(&self) -> Self::Node;
    fn children(&self, parent: &Self::Node) -> Vec<Self::Node>;
    /// Children with defect expansion enabled (used when expanding a defect
    /// node in the beam driver).
    fn children_expanded(&self, parent: &Self::Node) -> Vec<Self::Node> {
        self.children(parent)
    }
    fn better(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool;
    fn bound(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool;
    fn full(&self, node: &Self::Node) -> bool;
    fn guide_less(&self, node_1: &Self::Node, node_2: &Self::Node) -> bool;

    fn comparable(&self, _node: &Self::Node) -> bool {
        true
    }
    fn dominates(&self, _node_1: &Self::Node, _node_2: &Self::Node) -> bool {
        false
    }
    fn is_defect_insertion(&self, _node: &Self::Node) -> bool {
        false
    }
    fn trim_children(&self, _parent: &Self::Node, _children: &mut Vec<Self::Node>) {}

    fn parent(node: &Self::Node) -> Option<usize>;
    fn set_parent(node: &mut Self::Node, parent: Option<usize>);
    fn id(node: &Self::Node) -> i64;
    fn hidden(_node: &Self::Node) -> bool {
        false
    }
    fn set_hidden(_node: &mut Self::Node, _hidden: bool) {}
    fn depth(node: &Self::Node) -> i64;
    fn history_key(node: &Self::Node) -> Vec<ItemPos>;

    /// JSON search-tree export hooks.
    fn json_export(&self, _arena: &[Self::Node], _node: usize) -> Option<serde_json::Value> {
        None
    }
    fn json_export_init(&self) -> Option<serde_json::Value> {
        None
    }

    /// Level-wise beam search hooks. They are only used by
    /// `iterative_beam_search`.
    fn infertile(&self, _node: &Self::Node) -> bool {
        false
    }
    fn next_child(&self, _node: &mut Self::Node) -> Option<Self::Node> {
        None
    }
}

/// Parameters of the iterative beam search.
#[derive(Clone, Debug)]
pub struct IterativeBeamSearch2Parameters {
    /// Growth factor of the size of the queue.
    pub growth_factor: f64,
    /// Minimum size of the queue.
    pub minimum_size_of_the_queue: usize,
    /// Maximum size of the queue.
    pub maximum_size_of_the_queue: usize,
    /// Maximum number of nodes expanded (`usize::MAX`: none).
    pub maximum_number_of_nodes_expanded: usize,
    /// Maximum size of the solution pool.
    pub maximum_size_of_the_solution_pool: usize,
    /// Share the dominance history across all depth levels.
    pub global_history: bool,
    /// Base path of the JSON search-tree output.
    pub json_search_tree_path: Option<String>,
    /// Time limit in seconds.
    pub time_limit: f64,
}

impl Default for IterativeBeamSearch2Parameters {
    fn default() -> Self {
        IterativeBeamSearch2Parameters {
            growth_factor: 2.0,
            minimum_size_of_the_queue: 1,
            maximum_size_of_the_queue: 100_000_000,
            maximum_number_of_nodes_expanded: usize::MAX,
            maximum_size_of_the_solution_pool: 10,
            global_history: false,
            json_search_tree_path: None,
            time_limit: 10.0,
        }
    }
}

/// Output of the iterative beam search.
pub struct IterativeBeamSearch2Output<Node> {
    /// Arena of the nodes.
    pub arena: Vec<Node>,
    /// Index of the best solution node in `arena`.
    pub best_node: usize,
    /// True if all the search space was explored.
    pub optimal: bool,
    /// Maximum queue size reached.
    pub maximum_size_of_the_queue: usize,
    /// Number of nodes generated.
    pub number_of_nodes_generated: usize,
    /// Number of nodes expanded.
    pub number_of_nodes_expanded: usize,
}

struct SolutionPool {
    nodes: Vec<usize>,
    maximum_size: usize,
}

impl SolutionPool {
    fn new(maximum_size: usize) -> Self {
        SolutionPool {
            nodes: Vec::new(),
            maximum_size: maximum_size.max(1),
        }
    }

    fn worst(&self) -> Option<usize> {
        self.nodes.last().copied()
    }

    fn best(&self) -> Option<usize> {
        self.nodes.first().copied()
    }
}

fn solution_before<S: BeamSearchBranchingScheme>(
    scheme: &S,
    arena: &[S::Node],
    node_1: usize,
    node_2: usize,
) -> bool {
    if scheme.better(&arena[node_1], &arena[node_2]) {
        true
    } else if scheme.better(&arena[node_2], &arena[node_1]) {
        false
    } else {
        S::id(&arena[node_1]) < S::id(&arena[node_2])
    }
}

fn add_to_pool<S: BeamSearchBranchingScheme>(
    scheme: &S,
    arena: &[S::Node],
    pool: &mut SolutionPool,
    node: usize,
) {
    if pool.nodes.len() >= pool.maximum_size {
        if let Some(worst) = pool.worst() {
            if !solution_before(scheme, arena, node, worst) {
                return;
            }
        }
    }
    let position = pool
        .nodes
        .partition_point(|&other| solution_before(scheme, arena, other, node));
    pool.nodes.insert(position, node);
    if pool.nodes.len() > pool.maximum_size {
        pool.nodes.pop();
    }
}

fn queue_less<S: BeamSearchBranchingScheme>(
    scheme: &S,
    arena: &[S::Node],
    node_1: usize,
    node_2: usize,
) -> bool {
    if scheme.guide_less(&arena[node_1], &arena[node_2]) {
        true
    } else if scheme.guide_less(&arena[node_2], &arena[node_1]) {
        false
    } else {
        S::id(&arena[node_1]) < S::id(&arena[node_2])
    }
}

fn remove_from_history(history: &mut HashMap<Vec<ItemPos>, Vec<usize>>, node: usize) {
    let key = history
        .iter()
        .find(|(_, nodes)| nodes.contains(&node))
        .map(|(key, _)| key.clone());
    if let Some(key) = key {
        if let Some(nodes) = history.get_mut(&key) {
            nodes.retain(|&other| other != node);
            if nodes.is_empty() {
                history.remove(&key);
            }
        }
    }
}

fn add_to_history_and_queue<S: BeamSearchBranchingScheme>(
    scheme: &S,
    arena: &[S::Node],
    history: &mut HashMap<Vec<ItemPos>, Vec<usize>>,
    queue: &mut Vec<usize>,
    node: usize,
) -> bool {
    if scheme.comparable(&arena[node]) {
        let key = S::history_key(&arena[node]);
        let nodes = history.entry(key).or_default();
        if nodes
            .iter()
            .any(|&other| scheme.dominates(&arena[other], &arena[node]))
        {
            return false;
        }
        let mut dominated = Vec::new();
        nodes.retain(|&other| {
            if scheme.dominates(&arena[node], &arena[other]) {
                dominated.push(other);
                false
            } else {
                true
            }
        });
        for other in dominated {
            queue.retain(|&queued| queued != other);
        }
        nodes.push(node);
    }
    let position = queue.partition_point(|&other| queue_less(scheme, arena, other, node));
    queue.insert(position, node);
    true
}

/// Port of `treesearchsolver::iterative_beam_search_2`.
pub fn iterative_beam_search_2<S: BeamSearchBranchingScheme>(
    scheme: &S,
    parameters: &IterativeBeamSearch2Parameters,
) -> Result<IterativeBeamSearch2Output<S::Node>> {
    let start = Instant::now();
    let mut arena: Vec<S::Node> = vec![scheme.root()];
    let mut pool = SolutionPool::new(parameters.maximum_size_of_the_solution_pool);
    add_to_pool(scheme, &arena, &mut pool, 0);
    let mut number_of_nodes_generated = 1;
    let mut number_of_nodes_expanded = 0;
    let mut maximum_size_reached = parameters.minimum_size_of_the_queue.max(1);
    let mut optimal = false;

    let mut queue_size = parameters.minimum_size_of_the_queue.max(1);
    let mut json_nodes = serde_json::Map::new();
    loop {
        maximum_size_reached = maximum_size_reached.max(queue_size);
        let mut queues: Vec<Vec<usize>> = vec![Vec::new()];
        let mut histories: Vec<HashMap<Vec<ItemPos>, Vec<usize>>> = vec![HashMap::new()];
        queues[0].push(0);
        let mut current_depth: usize = 0;
        let mut stop = true;
        let mut end = false;

        loop {
            while !queues[current_depth].is_empty() {
                let current_node = queues[current_depth].remove(0);
                if parameters.json_search_tree_path.is_some() {
                    if let Some(value) = scheme.json_export(&arena, current_node) {
                        let id = value["Id"].as_i64().unwrap_or(0).to_string();
                        json_nodes.insert(id, value);
                    }
                }
                let worst = pool.worst().unwrap_or(current_node);
                if scheme.bound(&arena[current_node], &arena[worst]) {
                    continue;
                }
                if start.elapsed().as_secs_f64() > parameters.time_limit.max(0.0) {
                    end = true;
                    break;
                }
                let mut children = scheme.children(&arena[current_node]);
                let mut position = 0;
                while position < children.len() {
                    if scheme.is_defect_insertion(&children[position])
                        && !S::hidden(&children[position])
                    {
                        S::set_hidden(&mut children[position], true);
                        let defect_children = scheme.children_expanded(&children[position].clone());
                        if std::env::var("DEBUG_BEAM").is_ok()
                            && S::depth(&arena[current_node]) >= 2
                        {
                            eprintln!(
                                "expand defect children {} for defect depth {} items {}",
                                defect_children.len(),
                                S::depth(&children[position]),
                                S::depth(&children[position]),
                            );
                        }
                        children.extend(defect_children);
                    }
                    position += 1;
                }
                scheme.trim_children(&arena[current_node], &mut children);
                number_of_nodes_expanded += 1;
                let base = arena.len();
                let mut batch_ids: HashMap<i64, usize> = HashMap::new();
                for (position, child) in children.iter().enumerate() {
                    batch_ids.insert(S::id(child), base + position);
                }
                let current_id = S::id(&arena[current_node]);
                for (position, mut child) in children.into_iter().enumerate() {
                    let child_index = base + position;
                    let parent_id = S::parent(&child)
                        .map(|parent| parent as i64 + 1)
                        .unwrap_or(-1);
                    S::set_parent(
                        &mut child,
                        if parent_id == current_id {
                            Some(current_node)
                        } else {
                            batch_ids.get(&parent_id).copied().or(Some(current_node))
                        },
                    );
                    arena.push(child);
                    number_of_nodes_generated += 1;
                    if parameters.json_search_tree_path.is_some() {
                        if let Some(value) = scheme.json_export(&arena, child_index) {
                            let id = value["Id"].as_i64().unwrap_or(0).to_string();
                            json_nodes.insert(id, value);
                        }
                    }
                    if S::hidden(&arena[child_index]) {
                        continue;
                    }
                    let child_depth = S::depth(&arena[child_index]).max(0) as usize;
                    if let Some(worst) = pool.worst() {
                        if scheme.better(&arena[child_index], &arena[worst]) {
                            add_to_pool(scheme, &arena, &mut pool, child_index);
                        }
                    } else {
                        add_to_pool(scheme, &arena, &mut pool, child_index);
                    }
                    while queues.len() <= child_depth {
                        queues.push(Vec::new());
                    }
                    while histories.len() <= child_depth {
                        histories.push(HashMap::new());
                    }
                    let worst = pool.worst().unwrap_or(child_index);
                    if !scheme.full(&arena[child_index])
                        && !scheme.bound(&arena[child_index], &arena[worst])
                    {
                        if queues[child_depth].len() >= queue_size {
                            stop = false;
                        }
                        let insert = queues[child_depth].len() < queue_size
                            || queues[child_depth]
                                .last()
                                .map(|&worst_queued| {
                                    queue_less(scheme, &arena, child_index, worst_queued)
                                })
                                .unwrap_or(true);
                        if insert {
                            add_to_history_and_queue(
                                scheme,
                                &arena,
                                &mut histories[child_depth],
                                &mut queues[child_depth],
                                child_index,
                            );
                            if queues[child_depth].len() > queue_size {
                                if let Some(removed) = queues[child_depth].pop() {
                                    remove_from_history(&mut histories[child_depth], removed);
                                }
                            }
                        }
                    }
                }
                if number_of_nodes_expanded >= parameters.maximum_number_of_nodes_expanded {
                    end = true;
                    break;
                }
            }
            if end {
                break;
            }
            current_depth += 1;
            let terminated = queues
                .iter()
                .skip(current_depth)
                .all(|queue| queue.is_empty());
            if terminated {
                break;
            }
        }

        if end {
            break;
        }
        if stop {
            optimal = true;
            break;
        }
        let next = ((queue_size as f64 * parameters.growth_factor) as usize).max(queue_size + 1);
        if next > parameters.maximum_size_of_the_queue {
            break;
        }
        queue_size = next;
    }

    let best_node = pool
        .best()
        .ok_or_else(|| Error::invalid("iterative beam search found no node"))?;
    if let Some(path) = &parameters.json_search_tree_path {
        let mut root = serde_json::Map::new();
        root.insert("Nodes".to_string(), serde_json::Value::Object(json_nodes));
        if let Some(init) = scheme.json_export_init() {
            root.insert("Init".to_string(), init);
        }
        let content = serde_json::to_string_pretty(&serde_json::Value::Object(root))
            .map_err(|error| Error::invalid(error.to_string()))?;
        let file_path = format!("{}_q_{}.json", path, maximum_size_reached);
        std::fs::write(&file_path, content)
            .map_err(|error| Error::invalid(format!("{}: {}", file_path, error)))?;
    }
    Ok(IterativeBeamSearch2Output {
        arena,
        best_node,
        optimal,
        maximum_size_of_the_queue: maximum_size_reached,
        number_of_nodes_generated,
        number_of_nodes_expanded,
    })
}

/// Port of `treesearchsolver::iterative_beam_search` (level-wise beam
/// search using the `next_child`/`infertile` hooks).
pub fn iterative_beam_search<S: BeamSearchBranchingScheme>(
    scheme: &S,
    parameters: &IterativeBeamSearch2Parameters,
) -> Result<IterativeBeamSearch2Output<S::Node>> {
    let start = Instant::now();
    let mut arena: Vec<S::Node> = vec![scheme.root()];
    let mut pool = SolutionPool::new(parameters.maximum_size_of_the_solution_pool);
    add_to_pool(scheme, &arena, &mut pool, 0);
    let mut number_of_nodes_generated = 1;
    let mut number_of_nodes_expanded = 0;
    let mut maximum_size_reached = parameters.minimum_size_of_the_queue.max(1);
    let mut optimal = false;

    let mut queue_size = parameters.minimum_size_of_the_queue.max(1);
    loop {
        maximum_size_reached = maximum_size_reached.max(queue_size);
        let mut queues: Vec<Vec<usize>> = vec![Vec::new()];
        let mut histories: Vec<HashMap<Vec<ItemPos>, Vec<usize>>> = Vec::new();
        let mut global_history: HashMap<Vec<ItemPos>, Vec<usize>> = HashMap::new();
        queues[0].push(0);
        let mut current_depth: usize = 0;
        let mut stop = true;
        let mut end = false;

        loop {
            while !queues[current_depth].is_empty() {
                let current_node = queues[current_depth].remove(0);
                let worst = pool.worst().unwrap_or(current_node);
                if scheme.bound(&arena[current_node], &arena[worst]) {
                    continue;
                }
                if start.elapsed().as_secs_f64() > parameters.time_limit.max(0.0) {
                    end = true;
                    break;
                }
                let mut all_children_generated = false;
                for _ in 0..queue_size {
                    if scheme.infertile(&arena[current_node]) {
                        all_children_generated = true;
                        break;
                    }
                    let Some(mut child) = scheme.next_child(&mut arena[current_node]) else {
                        continue;
                    };
                    S::set_parent(&mut child, Some(current_node));
                    arena.push(child);
                    let child_index = arena.len() - 1;
                    number_of_nodes_generated += 1;
                    let child_depth = S::depth(&arena[child_index]).max(0) as usize;
                    if let Some(worst) = pool.worst() {
                        if scheme.better(&arena[child_index], &arena[worst]) {
                            add_to_pool(scheme, &arena, &mut pool, child_index);
                        }
                    } else {
                        add_to_pool(scheme, &arena, &mut pool, child_index);
                    }
                    while queues.len() <= child_depth {
                        queues.push(Vec::new());
                    }
                    while histories.len() <= child_depth {
                        histories.push(HashMap::new());
                    }
                    let worst = pool.worst().unwrap_or(child_index);
                    if !scheme.full(&arena[child_index])
                        && !scheme.bound(&arena[child_index], &arena[worst])
                    {
                        if queues[child_depth].len() >= queue_size {
                            stop = false;
                        }
                        let insert = queues[child_depth].len() < queue_size
                            || queues[child_depth]
                                .last()
                                .map(|&worst_queued| {
                                    queue_less(scheme, &arena, child_index, worst_queued)
                                })
                                .unwrap_or(true);
                        if insert {
                            if parameters.global_history {
                                add_to_history_and_queue(
                                    scheme,
                                    &arena,
                                    &mut global_history,
                                    &mut queues[child_depth],
                                    child_index,
                                );
                            } else {
                                add_to_history_and_queue(
                                    scheme,
                                    &arena,
                                    &mut histories[child_depth],
                                    &mut queues[child_depth],
                                    child_index,
                                );
                            }
                            if queues[child_depth].len() > queue_size {
                                if let Some(removed) = queues[child_depth].pop() {
                                    if parameters.global_history {
                                        remove_from_history(&mut global_history, removed);
                                    } else {
                                        remove_from_history(&mut histories[child_depth], removed);
                                    }
                                }
                            }
                        }
                    }
                    if number_of_nodes_expanded >= parameters.maximum_number_of_nodes_expanded {
                        end = true;
                        break;
                    }
                }
                number_of_nodes_expanded += 1;
                if !all_children_generated {
                    stop = false;
                }
                if end {
                    break;
                }
            }
            if end {
                break;
            }
            current_depth += 1;
            let terminated = queues
                .iter()
                .skip(current_depth)
                .all(|queue| queue.is_empty());
            if terminated {
                break;
            }
        }
        if end {
            break;
        }
        if stop {
            optimal = true;
            break;
        }
        let next = ((queue_size as f64 * parameters.growth_factor) as usize).max(queue_size + 1);
        if next > parameters.maximum_size_of_the_queue {
            break;
        }
        queue_size = next;
    }
    let best_node = pool
        .best()
        .ok_or_else(|| Error::invalid("iterative beam search found no node"))?;
    Ok(IterativeBeamSearch2Output {
        arena,
        best_node,
        optimal,
        maximum_size_of_the_queue: maximum_size_reached,
        number_of_nodes_generated,
        number_of_nodes_expanded,
    })
}
