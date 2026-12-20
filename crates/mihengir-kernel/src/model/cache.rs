//! The evaluator's memo cache.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{ByteCount, NodeKey};
use crate::boolean::BooleanReport;
use crate::geom::Curve;
use crate::profile::Sketch;
use crate::topo::Body;

// The estimated size of each entity in bytes, with its share of the ids
// other entities keep of it. Fixed numbers, not `size_of`, so that a budget
// decides alike on 32-bit and 64-bit platforms; a test keeps them at or
// above the sizes on 64-bit ones.
const SURFACE_BYTES: u64 = 512;
const FACE_BYTES: u64 = 112;
const NEW_FACE_BYTES: u64 = FACE_BYTES + crate::topo::Lineage::INITIAL_BYTES;
const LOOP_BYTES: u64 = 40;
const COEDGE_BYTES: u64 = 20;
const EDGE_BYTES: u64 = 176;
const VERTEX_BYTES: u64 = 24;
/// A solid with its one outer shell, or a void.
const SHELL_BYTES: u64 = 72;
/// A point of a sampled curve.
const POINT_BYTES: u64 = 24;
/// What an entry takes without its body and report: key, record and the
/// nodes of the ordered maps.
const ENTRY_BYTES: u64 = 256;
/// One attempt of a boolean report, with its rejection's message.
const ATTEMPT_BYTES: u64 = 512;

/// The estimated memory of the extrusion of `sketch`, which is less where
/// segments merge. A revolved sketch takes at most as much: a segment on the
/// axis has no face, and an arc that has two ends on one such segment.
pub(super) fn swept_bytes(sketch: &Sketch) -> u64 {
    let sides = sketch.segment_count() as u64;
    let loops = sketch.loops().count() as u64;
    (SURFACE_BYTES + NEW_FACE_BYTES) * (sides + 2)
        + LOOP_BYTES * (sides + 2 * loops)
        + (6 * COEDGE_BYTES + 3 * EDGE_BYTES + 2 * VERTEX_BYTES) * sides
        + SHELL_BYTES
}

/// The estimated memory of `sketch` swept along a path of `points` points: at
/// most as many solids like an extrusion as it has straights and bends.
pub(super) fn path_bytes(sketch: &Sketch, points: usize) -> u64 {
    swept_bytes(sketch).saturating_mul(2 * points as u64)
}

/// Four strips per turn and five closing faces. Each edge has two uses.
pub(super) fn thread_bytes(turns: u32) -> u64 {
    // The operation rejects these counts before allocating a body.
    if !crate::ops::valid_thread_turns(turns) {
        return 0;
    }
    let n = u64::from(turns);
    (SURFACE_BYTES + NEW_FACE_BYTES + LOOP_BYTES) * (4 * n + 5)
        + (EDGE_BYTES + 2 * COEDGE_BYTES) * (8 * n + 9)
        + VERTEX_BYTES * (4 * n + 6)
        + SHELL_BYTES
}

/// The estimated memory of `body`.
pub(super) fn body_bytes(body: &Body) -> u64 {
    let count = |n: usize| n as u64;
    let curve_points: usize = body
        .edges()
        .map(|(_, edge)| match edge.curve() {
            Curve::Polyline(curve) => curve.points().len(),
            Curve::Intersection(curve) => curve.points().len(),
            _ => 0,
        })
        .sum();
    let intersections = body
        .edges()
        .filter(|(_, edge)| matches!(edge.curve(), Curve::Intersection(_)))
        .count();
    SURFACE_BYTES * count(body.surfaces().len() + 2 * intersections)
        + body
            .faces()
            .map(|(_, face)| FACE_BYTES + face.lineage.bytes())
            .sum::<u64>()
        + LOOP_BYTES * count(body.boundaries().count())
        + COEDGE_BYTES * count(body.coedges().count())
        + EDGE_BYTES * count(body.edges().count())
        + VERTEX_BYTES * count(body.vertices().count())
        + SHELL_BYTES * count(body.shells().count())
        + POINT_BYTES * count(curve_points)
}

/// What an evaluation must know about a node even when it does not need its
/// body: what the node costs and what its boolean reported. Far smaller
/// than a body, it outlives it in the cache, so that budgets and reports do
/// not depend on which bodies were evicted.
#[derive(Clone, Debug)]
pub(super) struct Record {
    /// The proxy triangles of its boolean, zero for other nodes.
    pub triangles: u64,
    /// The limit the triangles were counted within. Under a smaller one the
    /// count might have been given up.
    pub counted_within: u32,
    /// The estimated memory of its body.
    pub body_bytes: u64,
    /// Cost of appending one placement or copy to every source path.
    pub extension_bytes: u64,
    /// The report of its boolean.
    pub report: Option<Arc<BooleanReport>>,
}

impl Record {
    fn bytes(&self) -> u64 {
        let attempts = self.report.as_ref().map_or(0, |r| r.attempts.len());
        ENTRY_BYTES + ATTEMPT_BYTES * attempts as u64
    }
}

/// Which half of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    Record,
}

#[derive(Debug)]
struct Entry {
    record: Record,
    record_stamp: u64,
    body: Option<(Arc<Body>, u64)>,
}

/// Bodies and records by key, at most `capacity` estimated bytes.
///
/// What was used longest ago goes first; a body and its record are used,
/// and go, separately, the body before the record. "When" is a counter that
/// only the evaluating thread moves on, in graph order, so which entries
/// are kept depends on the sequence of evaluations and not on threads.
#[derive(Debug)]
pub(super) struct Cache {
    capacity: u64,
    used: u64,
    next_stamp: u64,
    entries: BTreeMap<NodeKey, Entry>,
    /// The halves of all entries by when they were last used.
    order: BTreeMap<u64, (NodeKey, Part)>,
}

impl Cache {
    pub fn new(capacity: ByteCount) -> Self {
        Self {
            capacity: capacity.get(),
            used: 0,
            next_stamp: 0,
            entries: BTreeMap::new(),
            order: BTreeMap::new(),
        }
    }

    pub const fn used(&self) -> ByteCount {
        ByteCount::new(self.used)
    }

    pub fn clear(&mut self) {
        *self = Self::new(ByteCount::new(self.capacity));
    }

    /// The record of `key` and whether its body is here. Does not count as
    /// a use.
    pub fn peek(&self, key: NodeKey) -> Option<(&Record, bool)> {
        self.entries
            .get(&key)
            .map(|entry| (&entry.record, entry.body.is_some()))
    }

    /// Marks the record of `key` as used, and its body too if `body` is
    /// asked for, and returns the body asked for.
    pub fn touch(&mut self, key: NodeKey, body: bool) -> Option<Arc<Body>> {
        let entry = self.entries.get_mut(&key)?;
        let mut stamp = |old: &mut u64, part| {
            self.order.remove(old);
            *old = self.next_stamp;
            self.order.insert(self.next_stamp, (key, part));
            self.next_stamp += 1;
        };
        let found = match &mut entry.body {
            Some((found, old)) if body => {
                stamp(old, Part::Body);
                Some(Arc::clone(found))
            }
            _ => None,
        };
        stamp(&mut entry.record_stamp, Part::Record);
        found
    }

    /// Keeps a node's result, replacing what is here under its key, and
    /// evicts what no longer fits.
    pub fn insert(&mut self, key: NodeKey, record: Record, body: Arc<Body>) {
        self.remove(key, Part::Body);
        self.remove(key, Part::Record);
        // A body larger than the cache would evict everything else first.
        let fits = record.body_bytes.saturating_add(record.bytes()) <= self.capacity;
        let body = fits.then(|| {
            self.used += record.body_bytes;
            (body, self.stamp(key, Part::Body))
        });
        self.used += record.bytes();
        let record_stamp = self.stamp(key, Part::Record);
        self.entries.insert(
            key,
            Entry {
                record,
                record_stamp,
                body,
            },
        );
        while self.used > self.capacity {
            let Some((_, &(oldest, part))) = self.order.first_key_value() else {
                break;
            };
            self.remove(oldest, part);
        }
    }

    fn stamp(&mut self, key: NodeKey, part: Part) -> u64 {
        let stamp = self.next_stamp;
        self.next_stamp += 1;
        self.order.insert(stamp, (key, part));
        stamp
    }

    /// Removes one half of an entry. The record goes last: its stamp is
    /// always newer than the body's.
    fn remove(&mut self, key: NodeKey, part: Part) {
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        match part {
            Part::Body => {
                if let Some((_, stamp)) = entry.body.take() {
                    self.order.remove(&stamp);
                    self.used -= entry.record.body_bytes;
                }
            }
            Part::Record => {
                self.order.remove(&entry.record_stamp);
                self.used -= entry.record.bytes();
                self.entries.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Surface;
    use crate::math::Length;
    use crate::model::Operation;
    use crate::topo::{Coedge, Edge, Face, FeatureId, Loop, Shell, Solid, Vertex};

    fn key(id: u64) -> NodeKey {
        NodeKey::of(&Operation::Sphere {
            feature: FeatureId::new(id),
            radius: Length::from_mm(1.0),
        })
    }

    fn insert(cache: &mut Cache, id: u64, body_bytes: u64) {
        let record = Record {
            triangles: 0,
            counted_within: 0,
            body_bytes,
            extension_bytes: 0,
            report: None,
        };
        cache.insert(key(id), record, Arc::new(Body::default()));
    }

    /// For each id: `b` with its body, `r` with its record only, `-` gone.
    fn state(cache: &Cache, ids: core::ops::Range<u64>) -> String {
        ids.map(|id| match cache.peek(key(id)) {
            Some((_, true)) => 'b',
            Some((_, false)) => 'r',
            None => '-',
        })
        .collect()
    }

    #[test]
    fn the_least_recently_used_body_goes_first_and_its_record_after_it() {
        let mut cache = Cache::new(ByteCount::new(3 * ENTRY_BYTES + 3000));
        for id in 0..3 {
            insert(&mut cache, id, 1000);
        }
        assert_eq!(state(&cache, 0..3), "bbb");
        assert!(cache.touch(key(0), true).is_some());
        // Only the record of 1 is used, so its body is still the oldest.
        assert!(cache.touch(key(1), false).is_none());
        insert(&mut cache, 3, 500);
        assert_eq!(state(&cache, 0..4), "brbb");
        insert(&mut cache, 4, 2000);
        assert_eq!(state(&cache, 0..5), "rr-bb");
        assert_eq!(cache.used().get(), 4 * ENTRY_BYTES + 2500);
    }

    #[test]
    fn a_body_larger_than_the_cache_leaves_the_rest_alone() {
        let mut cache = Cache::new(ByteCount::new(2 * ENTRY_BYTES + 1000));
        insert(&mut cache, 0, 1000);
        insert(&mut cache, 1, 5000);
        assert_eq!(state(&cache, 0..2), "br");
        let mut none = Cache::new(ByteCount::new(0));
        insert(&mut none, 0, 0);
        assert_eq!(state(&none, 0..1), "-");
        assert_eq!(none.used().get(), 0);
        assert!(none.order.is_empty());
    }

    #[test]
    fn inserting_again_replaces() {
        let mut cache = Cache::new(ByteCount::new(1 << 20));
        insert(&mut cache, 0, 1000);
        insert(&mut cache, 0, 1000);
        assert_eq!(cache.used().get(), ENTRY_BYTES + 1000);
        assert_eq!(cache.order.len(), 2);
    }

    /// The estimate of an entity is not below its size in its arena and in
    /// the id lists that name it.
    #[test]
    fn entity_estimates_cover_the_entities() {
        let id = 4;
        let sizes = [
            (SURFACE_BYTES, size_of::<Surface>()),
            (FACE_BYTES, size_of::<Face>() + id),
            (LOOP_BYTES, size_of::<Loop>() + id),
            (COEDGE_BYTES, size_of::<Coedge>() + id),
            (EDGE_BYTES, size_of::<Edge>()),
            (VERTEX_BYTES, size_of::<Vertex>()),
            (SHELL_BYTES, size_of::<Solid>() + size_of::<Shell>() + id),
        ];
        for (estimate, size) in sizes {
            assert!(estimate >= size as u64, "{sizes:?}");
        }
    }
}
