use super::{
    ActionCategory, ActionImplementation, ActionTarget, CustomAction, Workflow, WorkflowEdge, draft,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(super) fn data_edges(flow: &Workflow) -> Vec<WorkflowEdge> {
    let mut edges = flow.edges.clone();
    let mut destinations: BTreeSet<_> = edges
        .iter()
        .map(|edge| (edge.to_step_id.clone(), edge.to_input.clone()))
        .collect();
    for step in &flow.steps {
        for (input, value) in &step.parameters {
            if let Some((source, output)) = draft::step_output_binding(value)
                && destinations.insert((step.id.clone(), input.clone()))
            {
                edges.push(WorkflowEdge {
                    id: String::new(),
                    from_step_id: source.to_owned(),
                    from_output: output.to_owned(),
                    to_step_id: step.id.clone(),
                    to_input: input.clone(),
                });
            }
        }
    }
    edges
}

pub(super) fn phase(action: Option<&CustomAction>) -> usize {
    let Some(action) = action else { return 2 };
    match &action.implementation {
        ActionImplementation::DirectorySnapshot | ActionImplementation::ParsePlaylist => 0,
        ActionImplementation::DownloadTracks => 1,
        ActionImplementation::RunProgram | ActionImplementation::PowerOperation => 3,
        ActionImplementation::Script { source } if source.contains("ctx.download.") => 1,
        ActionImplementation::Script { source }
            if source.contains("ctx.playlist.") || source.contains("ctx.fs.scanAudio") =>
        {
            0
        }
        _ => match (action.target, action.category) {
            (ActionTarget::System, _) | (_, ActionCategory::Verify) => 3,
            (ActionTarget::Playlist, _) | (_, ActionCategory::Trigger) => 0,
            (ActionTarget::Workflow, _) => 1,
            _ => 2,
        },
    }
}

pub(super) fn layers(flow: &Workflow, edges: &[WorkflowEdge], phases: &[usize]) -> Vec<Vec<usize>> {
    let count = flow.steps.len();
    let indices: HashMap<_, _> = flow
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| (step.id.as_str(), index))
        .collect();
    let pairs: BTreeSet<_> = edges
        .iter()
        .filter_map(|edge| {
            let from = *indices.get(edge.from_step_id.as_str())?;
            let to = *indices.get(edge.to_step_id.as_str())?;
            (from != to).then_some((from, to))
        })
        .collect();
    if pairs.is_empty() {
        return (0..count).map(|index| vec![index]).collect();
    }

    let mut incoming = vec![Vec::new(); count];
    let mut outgoing = vec![Vec::new(); count];
    for (source, target) in pairs {
        outgoing[source].push(target);
        incoming[target].push(source);
    }
    let mut pending: Vec<_> = incoming.iter().map(Vec::len).collect();
    let mut ready: BTreeSet<_> = (0..count).filter(|&index| pending[index] == 0).collect();
    let mut rank = phases.to_vec();
    while let Some(source) = ready.pop_first() {
        for &target in &outgoing[source] {
            rank[target] = rank[target].max(rank[source] + 1);
            pending[target] -= 1;
            if pending[target] == 0 {
                ready.insert(target);
            }
        }
    }
    let last_rank = rank.iter().copied().max().unwrap_or_default();
    let mut grouped = BTreeMap::<usize, Vec<usize>>::new();
    for (index, rank) in rank.into_iter().enumerate() {
        let rank = if pending[index] == 0 {
            rank
        } else {
            last_rank + index + 1
        };
        grouped.entry(rank).or_default().push(index);
    }
    let mut grouped: Vec<_> = grouped.into_values().collect();
    let mut order = vec![0; count];
    for layer in &mut grouped {
        order_layer(layer, &incoming, &mut order);
    }
    for layer in grouped.iter_mut().rev() {
        order_layer(layer, &outgoing, &mut order);
    }
    for layer in &mut grouped {
        order_layer(layer, &incoming, &mut order);
    }
    grouped
}

fn order_layer(layer: &mut [usize], neighbors: &[Vec<usize>], order: &mut [usize]) {
    layer.sort_by_cached_key(|&index| {
        let adjacent = &neighbors[index];
        let center = if adjacent.is_empty() {
            order[index] * 1024
        } else {
            adjacent
                .iter()
                .map(|&neighbor| order[neighbor])
                .sum::<usize>()
                * 1024
                / adjacent.len()
        };
        (center, order[index], index)
    });
    for (position, &index) in layer.iter().enumerate() {
        order[index] = position;
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn intersects(self, other: Self, gap: f32) -> bool {
        self.x < other.x + other.w + gap
            && self.x + self.w + gap > other.x
            && self.y < other.y + other.h + gap
            && self.y + self.h + gap > other.y
    }
}

pub(super) fn place_layers(
    layers: &[Vec<usize>],
    rectangles: &mut [Rect],
    flow: &Workflow,
    width: f32,
) {
    const PAD: f32 = 24.;
    const GAP_X: f32 = 64.;
    const GAP_Y: f32 = 34.;
    let mut placed = Vec::new();
    for (rectangle, step) in rectangles.iter_mut().zip(&flow.steps) {
        if let (Some(x), Some(y)) = (step.x, step.y) {
            rectangle.x = x.max(12) as f32;
            rectangle.y = y.max(12) as f32;
            placed.push(*rectangle);
        }
    }
    let columns: Vec<_> = layers
        .iter()
        .map(|layer| {
            let width = layer
                .iter()
                .map(|&index| rectangles[index].w)
                .fold(0., f32::max);
            (layer, width)
        })
        .collect();
    let mut row_start = 0;
    let mut row_y = PAD;
    while row_start < columns.len() {
        let mut row_end = row_start + 1;
        let mut row_width = columns[row_start].1;
        while let Some((_, column_width)) = columns.get(row_end) {
            if row_width + GAP_X + column_width + 2. * PAD > width {
                break;
            }
            row_end += 1;
            row_width += GAP_X + column_width;
        }
        let row = &columns[row_start..row_end];
        let column_height = |layer: &[usize]| {
            layer
                .iter()
                .map(|&index| rectangles[index].h + GAP_Y)
                .sum::<f32>()
                - GAP_Y
        };
        let row_height = row
            .iter()
            .map(|(layer, _)| column_height(layer))
            .fold(0., f32::max);
        let heights: Vec<_> = row.iter().map(|(layer, _)| column_height(layer)).collect();
        let mut row_bottom = row_y + row_height;
        let mut column_x = ((width - row_width) / 2.).max(PAD);
        for ((layer, column_width), column_height) in row.iter().zip(heights) {
            let mut node_y = row_y + (row_height - column_height) / 2.;
            for &index in *layer {
                let step = &flow.steps[index];
                let rectangle = &mut rectangles[index];
                if step.x.is_some() && step.y.is_some() {
                    node_y += rectangle.h + GAP_Y;
                    continue;
                }
                rectangle.x = step.x.map_or(column_x, |x| x.max(12) as f32);
                rectangle.y = step.y.map_or(node_y, |y| y.max(12) as f32);
                while let Some(obstacle) = placed
                    .iter()
                    .find(|other| rectangle.intersects(**other, 12.))
                {
                    rectangle.y = obstacle.y + obstacle.h + GAP_Y;
                }
                placed.push(*rectangle);
                node_y = node_y.max(rectangle.y + rectangle.h + GAP_Y);
                row_bottom = row_bottom.max(rectangle.y + rectangle.h);
            }
            column_x += column_width + GAP_X;
        }
        row_y = row_bottom + 2. * GAP_Y;
        row_start = row_end;
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, data_edges, layers, phase, place_layers};
    use crate::workbench::{Workflow, WorkflowEdge, WorkflowStep, builtin_action_definition};
    use serde_json::json;

    fn workflow(ids: &[&str]) -> Workflow {
        Workflow {
            steps: ids
                .iter()
                .map(|id| WorkflowStep {
                    id: (*id).into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn edge(from: &str, to: &str) -> WorkflowEdge {
        WorkflowEdge {
            from_step_id: from.into(),
            to_step_id: to.into(),
            from_output: "out".into(),
            to_input: "value".into(),
            ..Default::default()
        }
    }

    #[test]
    fn explicit_and_parameter_edges_form_a_branch_and_join() {
        let mut flow = workflow(&["prepare", "left", "right", "join"]);
        flow.edges = vec![
            edge("prepare", "left"),
            edge("left", "join"),
            WorkflowEdge {
                to_input: "second".into(),
                ..edge("right", "join")
            },
        ];
        flow.steps[2].parameters.insert(
            "value".into(),
            json!({"$from":{"step":"prepare","output":"out"}}),
        );
        let edges = data_edges(&flow);
        assert_eq!(edges.len(), 4);
        assert_eq!(
            layers(&flow, &edges, &[0, 1, 1, 2]),
            [vec![0], vec![1, 2], vec![3]]
        );
        assert!(
            phase(builtin_action_definition("musicdesk.directory_snapshot").as_ref()) < phase(None)
        );
        for width in [390., 1150.] {
            let mut rectangles = vec![
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 210.,
                    h: 100.
                };
                4
            ];
            place_layers(
                &layers(&flow, &edges, &[0, 1, 1, 2]),
                &mut rectangles,
                &flow,
                width,
            );
            for (index, rect) in rectangles.iter().enumerate() {
                assert!(rect.x + rect.w <= width);
                assert!(
                    rectangles[..index]
                        .iter()
                        .all(|other| !rect.intersects(*other, 0.))
                );
            }
            if width > 1000. {
                assert!(rectangles[0].x < rectangles[1].x && rectangles[1].x < rectangles[3].x);
                assert_eq!(rectangles[1].x, rectangles[2].x);
            } else {
                assert!(rectangles[0].y < rectangles[1].y && rectangles[2].y < rectangles[3].y);
            }
        }
    }

    #[test]
    fn sequential_and_cyclic_inputs_are_stable_and_manual_positions_are_reserved() {
        assert!(layers(&workflow(&[]), &[], &[]).is_empty());
        let mut flow = workflow(&["pinned", "new"]);
        flow.steps[0].x = Some(80);
        flow.steps[0].y = Some(24);
        flow.steps[0].enabled = false;
        let layers_seq = layers(&flow, &[], &[3, 0]);
        assert_eq!(layers_seq, [vec![0], vec![1]]);
        assert_eq!(
            layers(
                &flow,
                &[edge("new", "pinned"), edge("pinned", "new")],
                &[2, 2]
            ),
            layers_seq
        );
        let mut rectangles = vec![
            Rect {
                x: 0.,
                y: 0.,
                w: 210.,
                h: 160.
            };
            2
        ];
        place_layers(&layers_seq, &mut rectangles, &flow, 390.);
        assert_eq!((rectangles[0].x, rectangles[0].y), (80., 24.));
        assert!(!rectangles[0].intersects(rectangles[1], 0.));
    }
}
