//! Incremental, rest-space scores for layer rigs.
//!
//! A changed bone invalidates only its own field, then only controls whose
//! contribution actually changed are renormalized. No frame/pose data enters
//! this cache: editing a rest joint, its radii or the authored geometry is the
//! only reason to rebuild an automatic binding.
use super::{Binding, BoneId, FAINT, Influence};
use std::collections::HashMap;

#[derive(Clone)]
struct BoneScores {
    stamp: Vec<u32>,
    values: Vec<f32>,
}

#[derive(Clone)]
pub(super) struct CachedScores {
    pub key: Vec<u32>,
    order: Vec<BoneId>,
    per_bone: HashMap<BoneId, BoneScores>,
    bindings: Vec<Binding>,
}

impl CachedScores {
    pub fn new(key: Vec<u32>, count: usize) -> Self {
        Self { key, order: Vec::new(), per_bone: HashMap::new(), bindings: vec![Binding::default(); count] }
    }

    pub fn dirty(&self, specs: &[(BoneId, Vec<u32>)]) -> Vec<usize> {
        specs.iter().enumerate().filter_map(|(i, (id, stamp))| {
            (!self.per_bone.get(id).is_some_and(|old| old.stamp == *stamp)).then_some(i)
        }).collect()
    }

    pub fn is_current(&self, specs: &[(BoneId, Vec<u32>)]) -> bool {
        self.order == specs.iter().map(|spec| spec.0).collect::<Vec<_>>() && self.dirty(specs).is_empty()
    }

    pub fn bindings(&self) -> Vec<Binding> { self.bindings.clone() }

    /// `changed` contains only bones with modified rest pose/capture values.
    /// The accumulated score from every *other* bone is reused bit for bit.
    pub fn apply(&mut self, specs: &[(BoneId, Vec<u32>)], changed: Vec<(BoneId, Vec<f32>)>) {
        let n = self.bindings.len();
        let mut touched = vec![false; n];
        let order: Vec<BoneId> = specs.iter().map(|s| s.0).collect();
        if self.order != order { touched.fill(true); }
        self.per_bone.retain(|id, entry| {
            if order.contains(id) { return true; }
            for (i, value) in entry.values.iter().enumerate() {
                if *value > 0.0 { touched[i] = true; }
            }
            false
        });
        for (id, values) in changed {
            let Some((_, stamp)) = specs.iter().find(|(key, _)| *key == id) else { continue };
            if values.len() != n { continue; }
            if let Some(old) = self.per_bone.get(&id) {
                for i in 0..n {
                    if old.values[i].to_bits() != values[i].to_bits() { touched[i] = true; }
                }
            } else {
                for (i, value) in values.iter().enumerate() {
                    if *value > 0.0 { touched[i] = true; }
                }
            }
            self.per_bone.insert(id, BoneScores { stamp: stamp.clone(), values });
        }
        self.order = order;
        for (i, dirty) in touched.into_iter().enumerate() {
            if !dirty { continue; }
            let mut binding = Binding {
                bones: self.order.iter().filter_map(|id| {
                    self.per_bone.get(id).and_then(|b| {
                        let weight = b.values[i];
                        (weight > 0.0 && weight.is_finite()).then_some(Influence(*id, weight))
                    })
                }).collect(),
                manual: false,
            };
            binding.normalize(|_| true);
            binding.bones.retain(|item| item.1 >= FAINT);
            binding.normalize(|_| true);
            self.bindings[i] = binding;
        }
    }
}

