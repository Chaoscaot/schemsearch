use super::{nbt_key::EntityKey, Hit, Shape};
use crate::Match;
use rayon::prelude::*;
use schemsearch_files::Entity;
use std::collections::{HashMap, VecDeque};

/// Tolerance for comparing relative floating-point entity coordinates.
/// Absorbs world-coordinate subtraction noise across all valid Minecraft coordinates
/// while remaining orders of magnitude smaller than sub-block offsets (e.g. 1/32 = 0.03125).
pub(super) const ENTITY_POS_EPS: f64 = 1e-4;

/// Outward padding for the X binary-search slice so floating-point rounding on
/// slice endpoints can never exclude a pair accepted by `<= ENTITY_POS_EPS`.
const SLICE_PAD: f64 = 2.0 * ENTITY_POS_EPS;

const PARALLEL_FILTER_THRESHOLD: usize = 1024;

struct EntityGroup {
    pos: [f64; 3],
    key: u32,
    count: usize,
}

fn norm_coord(v: f64) -> u64 {
    if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

pub(super) struct EntityIndex {
    pattern_shape: Shape,
    pattern_blocks: usize,
    pattern_total: usize,
    pattern_finite_count: usize,
    pattern_groups: Vec<EntityGroup>,
    /// Schematic entity groups with finite coordinates, sorted by `pos[0]`.
    schem_groups: Vec<EntityGroup>,
    schem_finite_total: usize,
    p_min_x: f64,
    p_max_x: f64,
    min_missing: usize,
}

impl EntityIndex {
    pub(super) fn new(
        schem_entities: &[Entity],
        pattern_entities: &[Entity],
        pattern_shape: Shape,
        pattern_blocks: usize,
    ) -> Self {
        let mut keys: HashMap<EntityKey, u32> = HashMap::new();
        let mut pattern_counts: Vec<usize> = vec![0]; // 1-indexed by key
        let mut pattern_group_map: HashMap<(u32, [u64; 3]), usize> = HashMap::new();
        let mut pattern_groups: Vec<EntityGroup> = Vec::new();
        let mut p_min_x = f64::INFINITY;
        let mut p_max_x = f64::NEG_INFINITY;
        let mut non_finite_pattern = 0usize;
        let mut pattern_finite_count = 0usize;

        for e in pattern_entities {
            if !e.pos.iter().all(|v| v.is_finite()) {
                non_finite_pattern += 1;
                continue;
            }
            pattern_finite_count += 1;
            let key = EntityKey::from_entity(e);
            let next = keys.len() as u32 + 1;
            let id = *keys.entry(key).or_insert(next);
            if id as usize == pattern_counts.len() {
                pattern_counts.push(0);
            }
            pattern_counts[id as usize] += 1;
            p_min_x = p_min_x.min(e.pos[0]);
            p_max_x = p_max_x.max(e.pos[0]);

            let gkey = (id, e.pos.map(norm_coord));
            if let Some(&idx) = pattern_group_map.get(&gkey) {
                pattern_groups[idx].count += 1;
            } else {
                let idx = pattern_groups.len();
                pattern_group_map.insert(gkey, idx);
                pattern_groups.push(EntityGroup {
                    pos: e.pos,
                    key: id,
                    count: 1,
                });
            }
        }

        let mut schem_counts: Vec<usize> = vec![0; pattern_counts.len()];
        let mut schem_group_map: HashMap<(u32, [u64; 3]), usize> = HashMap::new();
        let mut schem_groups: Vec<EntityGroup> = Vec::new();
        let mut schem_finite_total = 0usize;

        for e in schem_entities {
            if !e.pos.iter().all(|v| v.is_finite()) {
                continue;
            }
            schem_finite_total += 1;
            let id = if keys.is_empty() {
                0
            } else {
                keys.get(&EntityKey::from_entity(e)).copied().unwrap_or(0)
            };
            if id != 0 {
                schem_counts[id as usize] += 1;
            }
            let gkey = (id, e.pos.map(norm_coord));
            if let Some(&idx) = schem_group_map.get(&gkey) {
                schem_groups[idx].count += 1;
            } else {
                let idx = schem_groups.len();
                schem_group_map.insert(gkey, idx);
                schem_groups.push(EntityGroup {
                    pos: e.pos,
                    key: id,
                    count: 1,
                });
            }
        }
        schem_groups.sort_unstable_by(|a, b| a.pos[0].total_cmp(&b.pos[0]));

        let deficit: usize = pattern_counts
            .iter()
            .zip(&schem_counts)
            .skip(1)
            .map(|(p, s)| p.saturating_sub(*s))
            .sum();

        Self {
            pattern_shape,
            pattern_blocks,
            pattern_total: pattern_entities.len(),
            pattern_finite_count,
            pattern_groups,
            schem_groups,
            schem_finite_total,
            p_min_x,
            p_max_x,
            min_missing: non_finite_pattern + deficit,
        }
    }

    /// Upper bound on block mismatches (`m_b < block_skip`) for an origin to still be
    /// able to pass `threshold` after entity scoring. Uses `f64` matching `evaluate()`.
    pub(super) fn block_skip(&self, threshold: f32) -> i32 {
        if threshold.is_nan() || threshold >= 1.0 {
            return 0;
        }
        let max_block_skip = i32::try_from(self.pattern_blocks)
            .unwrap_or(i32::MAX - 1)
            .saturating_add(1);
        if threshold < 0.0 {
            return max_block_skip;
        }
        let base_total = self.pattern_blocks.saturating_add(self.pattern_total);
        let max_total = base_total.saturating_add(self.schem_finite_total);
        let q = 1.0_f64 - f64::from(threshold);
        // Add 4-ULP margin on max_total before ceiling so f64 rounding of `(base + d) * q`
        // can never exceed `ceil(base * q + slack) + d` even for very large schematics.
        let slack = if self.schem_finite_total > 0 {
            4.0 * f64::EPSILON * (max_total as f64)
        } else {
            0.0
        };
        let base_skip_f64 = ((base_total as f64) * q + slack).ceil() as i64;
        let base_skip = if self.pattern_total == 0 {
            let legacy =
                math::round::ceil((self.pattern_blocks as f32 * (1.0 - threshold)) as f64, 0)
                    as i64;
            base_skip_f64.max(legacy)
        } else {
            base_skip_f64
        };
        let bound = base_skip.saturating_sub(self.min_missing as i64);
        bound.clamp(0, i64::from(max_block_skip)) as i32
    }

    pub(super) fn evaluate(
        &self,
        ox: usize,
        oy: usize,
        oz: usize,
        block_mismatches: i32,
        threshold: f32,
    ) -> Option<Match> {
        let (matched, extra_in_window) = self.match_origin(ox, oy, oz);
        self.score_counts(ox, oy, oz, block_mismatches, matched, extra_in_window, threshold)
    }

    pub(super) fn score_counts(
        &self,
        ox: usize,
        oy: usize,
        oz: usize,
        block_mismatches: i32,
        matched: usize,
        extra_in_window: usize,
        threshold: f32,
    ) -> Option<Match> {
        let missing_pattern = self.pattern_total - matched;
        let total = self.pattern_blocks + self.pattern_total + extra_in_window;
        let entity_misses = i32::try_from(missing_pattern + extra_in_window).unwrap_or(i32::MAX);
        let not_matching = block_mismatches.saturating_add(entity_misses);
        // When a window involves no pattern or schematic entities, keep exact legacy f32
        // cutoff parity so an unrelated entity outside the window never flips a boundary.
        if self.pattern_total == 0 && extra_in_window == 0 {
            let blocks = self.pattern_blocks as f32;
            let skip = math::round::ceil((blocks * (1.0 - threshold)) as f64, 0) as i32;
            return (not_matching < skip).then_some(Match {
                x: ox as u16,
                y: oy as u16,
                z: oz as u16,
                percent: (blocks as i32 - not_matching) as f32 / blocks,
            });
        }
        let q = 1.0_f64 - f64::from(threshold);
        let skip = ((total as f64) * q).ceil();
        if (not_matching as f64) < skip {
            let matching = (total as i64 - i64::from(not_matching)) as f64;
            Some(Match {
                x: ox as u16,
                y: oy as u16,
                z: oz as u16,
                percent: (matching / total as f64) as f32,
            })
        } else {
            None
        }
    }

    pub(super) fn filter_hits(&self, hits: Vec<Hit>, threshold: f32, parallel: bool) -> Vec<Match> {
        if parallel && hits.len() >= PARALLEL_FILTER_THRESHOLD && rayon::current_num_threads() > 1 {
            return hits
                .into_par_iter()
                .filter_map(|hit| {
                    self.evaluate(
                        usize::from(hit.x),
                        usize::from(hit.y),
                        usize::from(hit.z),
                        hit.mismatches,
                        threshold,
                    )
                })
                .collect();
        }
        let mut out = Vec::with_capacity(hits.len().min(64));
        for hit in hits {
            if let Some(m) = self.evaluate(
                usize::from(hit.x),
                usize::from(hit.y),
                usize::from(hit.z),
                hit.mismatches,
                threshold,
            ) {
                out.push(m);
            }
        }
        out
    }

    /// Returns `(matched_pairs, extra_schematic_entities_in_window)`.
    pub(super) fn match_origin(&self, ox: usize, oy: usize, oz: usize) -> (usize, usize) {
        let (ox_f, oy_f, oz_f) = (ox as f64, oy as f64, oz as f64);
        let (wx_end, wy_end, wz_end) = (
            (ox + self.pattern_shape.w) as f64,
            (oy + self.pattern_shape.h) as f64,
            (oz + self.pattern_shape.l) as f64,
        );
        let (x_min, x_max) = if self.pattern_groups.is_empty() {
            (ox_f, wx_end)
        } else {
            (
                ox_f.min((ox_f + self.p_min_x - SLICE_PAD).next_down()),
                wx_end.max((ox_f + self.p_max_x + SLICE_PAD).next_up()),
            )
        };
        let lo = self.schem_groups.partition_point(|e| e.pos[0] < x_min);
        let hi = self.schem_groups.partition_point(|e| e.pos[0] <= x_max);
        let slice = &self.schem_groups[lo..hi];
        if slice.is_empty() {
            return (0, 0);
        }

        if self.pattern_groups.is_empty() {
            let extra = slice
                .iter()
                .filter(|e| {
                    e.pos[0] >= ox_f
                        && e.pos[0] < wx_end
                        && e.pos[1] >= oy_f
                        && e.pos[1] < wy_end
                        && e.pos[2] >= oz_f
                        && e.pos[2] < wz_end
                })
                .map(|e| e.count)
                .sum();
            return (0, extra);
        }

        let mut in_window_count = 0usize;
        let mut active_right: Vec<(usize, bool)> = Vec::new(); // (slice_idx, in_window)
        let mut edges_in: Vec<(usize, usize)> = Vec::new(); // (p_group_idx, active_r_idx)
        let mut edges_out: Vec<(usize, usize)> = Vec::new();

        for (local_idx, se) in slice.iter().enumerate() {
            let in_window = se.pos[0] >= ox_f
                && se.pos[0] < wx_end
                && se.pos[1] >= oy_f
                && se.pos[1] < wy_end
                && se.pos[2] >= oz_f
                && se.pos[2] < wz_end;
            if in_window {
                in_window_count += se.count;
            }
            if se.key == 0 {
                continue;
            }
            let mut r_node = None;
            for (p_idx, pe) in self.pattern_groups.iter().enumerate() {
                if pe.key == se.key
                    && (se.pos[0] - (ox_f + pe.pos[0])).abs() <= ENTITY_POS_EPS
                    && (se.pos[1] - (oy_f + pe.pos[1])).abs() <= ENTITY_POS_EPS
                    && (se.pos[2] - (oz_f + pe.pos[2])).abs() <= ENTITY_POS_EPS
                {
                    let r_idx = *r_node.get_or_insert_with(|| {
                        let id = active_right.len();
                        active_right.push((local_idx, in_window));
                        id
                    });
                    if in_window {
                        edges_in.push((p_idx, r_idx));
                    } else {
                        edges_out.push((p_idx, r_idx));
                    }
                }
            }
        }

        if edges_in.is_empty() && edges_out.is_empty() {
            return (0, in_window_count);
        }

        // Build flow network: SRC -> left groups -> active right groups -> SNK.
        let l_count = self.pattern_groups.len();
        let r_count = active_right.len();
        let src = 0usize;
        let snk = 1 + l_count + r_count;
        let mut net = FlowNet::new(snk + 1);

        for (u, pg) in self.pattern_groups.iter().enumerate() {
            net.add_edge(src, 1 + u, pg.count);
        }
        for (r_idx, &(local_idx, in_window)) in active_right.iter().enumerate() {
            if in_window {
                net.add_edge(1 + l_count + r_idx, snk, slice[local_idx].count);
            }
        }
        for &(u, r_idx) in &edges_in {
            let cap = self.pattern_groups[u]
                .count
                .min(slice[active_right[r_idx].0].count);
            net.add_edge(1 + u, 1 + l_count + r_idx, cap);
        }

        // Phase 1: maximize in-window matches first so extra_in_window is minimized.
        let matched_in = if edges_in.is_empty() {
            0
        } else {
            net.max_flow(src, snk)
        };

        // Phase 2: add out-of-window within-EPS edges and extend the flow.
        // BFS never traverses reverse edges out of `snk`, so flow on every
        // `r_in -> snk` edge stays saturated while total flow becomes maximal.
        let matched_total = if !edges_out.is_empty() && matched_in < self.pattern_finite_count {
            for (r_idx, &(local_idx, in_window)) in active_right.iter().enumerate() {
                if !in_window {
                    net.add_edge(1 + l_count + r_idx, snk, slice[local_idx].count);
                }
            }
            for &(u, r_idx) in &edges_out {
                let cap = self.pattern_groups[u]
                    .count
                    .min(slice[active_right[r_idx].0].count);
                net.add_edge(1 + u, 1 + l_count + r_idx, cap);
            }
            matched_in + net.max_flow(src, snk)
        } else {
            matched_in
        };

        (matched_total, in_window_count - matched_in)
    }
}

struct FlowEdge {
    to: usize,
    rev: usize,
    cap: usize,
}

struct FlowNet {
    adj: Vec<Vec<FlowEdge>>,
}

impl FlowNet {
    fn new(nodes: usize) -> Self {
        Self {
            adj: (0..nodes).map(|_| Vec::new()).collect(),
        }
    }

    fn add_edge(&mut self, from: usize, to: usize, cap: usize) {
        let from_rev = self.adj[to].len();
        let to_rev = self.adj[from].len();
        self.adj[from].push(FlowEdge {
            to,
            rev: from_rev,
            cap,
        });
        self.adj[to].push(FlowEdge {
            to: from,
            rev: to_rev,
            cap: 0,
        });
    }

    /// Iterative Edmonds-Karp max flow (BFS shortest augmenting paths).
    fn max_flow(&mut self, src: usize, snk: usize) -> usize {
        let n = self.adj.len();
        let mut total = 0usize;
        let mut parent = vec![(usize::MAX, 0usize); n];
        let mut queue = VecDeque::new();

        loop {
            parent.fill((usize::MAX, 0));
            parent[src] = (src, 0);
            queue.clear();
            queue.push_back(src);

            'bfs: while let Some(u) = queue.pop_front() {
                for (ei, edge) in self.adj[u].iter().enumerate() {
                    if edge.cap > 0 && parent[edge.to].0 == usize::MAX {
                        parent[edge.to] = (u, ei);
                        if edge.to == snk {
                            break 'bfs;
                        }
                        queue.push_back(edge.to);
                    }
                }
            }

            if parent[snk].0 == usize::MAX {
                break;
            }

            let mut push = usize::MAX;
            let mut cur = snk;
            while cur != src {
                let (prev, ei) = parent[cur];
                push = push.min(self.adj[prev][ei].cap);
                cur = prev;
            }

            let mut cur = snk;
            while cur != src {
                let (prev, ei) = parent[cur];
                let rev = self.adj[prev][ei].rev;
                self.adj[prev][ei].cap -= push;
                self.adj[cur][rev].cap += push;
                cur = prev;
            }

            total += push;
        }

        total
    }
}
