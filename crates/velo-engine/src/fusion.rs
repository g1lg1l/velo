//! Fuse a single-use chain into one full-size draw. The head can sample its
//! textures anywhere. Later stages must consume one pixel at the original UV.
//! Keep logical indices for automation, sleeping, probes and card previews.

use crate::compile::{Code, Plan};
use crate::{NodeSpec, Program, ShaderNode};
use std::collections::HashMap;

pub(crate) struct Group {
    pub nodes: Vec<usize>,
    pub program: usize,
}

#[derive(Default)]
pub(crate) struct Cache(HashMap<Vec<&'static str>, Option<Program>>);

fn grade(id: &str) -> bool {
    matches!(id, "color" | "levels" | "opacity" | "channels" | "key" | "output")
}

impl Cache {
    pub fn plan(&mut self, device: &wgpu::Device, plan: &Plan, specs: &[NodeSpec], programs: &mut Vec<Program>, keep: &[bool], half: &[bool]) -> Vec<Group> {
        let mut consumers = vec![0; specs.len()];
        for &src in specs.iter().flat_map(|s| s.inputs.iter().flatten()) {
            consumers[src] += 1;
        }
        let builtin = |n: usize| match plan.nodes[n].1 {
            Code::Builtin(id) if !half[n] => Some(id),
            _ => None,
        };
        let mut next = vec![None; specs.len()];
        let mut inner = vec![false; specs.len()];
        for (n, spec) in specs.iter().enumerate() {
            if let [Some(src)] = spec.inputs.as_slice()
                && consumers[*src] == 1
                && !keep[*src]
                && builtin(n).is_some_and(grade)
                && builtin(*src).is_some_and(|id| grade(id) || matches!(id, "transform" | "kaleido" | "blur" | "lumablur" | "crop" | "gradient"))
            {
                next[*src] = Some(n);
                inner[n] = true;
            }
        }
        let mut groups = Vec::new();
        let mut installed = HashMap::new();
        for start in 0..specs.len() {
            if inner[start] || next[start].is_none() {
                continue;
            }
            // Bound shader size and compilation cost even on very long chains.
            let mut cursor = Some(start);
            while let Some(first) = cursor {
                let mut nodes = vec![first];
                cursor = next[first];
                while nodes.len() < 8
                    && let Some(n) = cursor
                {
                    nodes.push(n);
                    cursor = next[n];
                }
                if nodes.len() < 2 {
                    break;
                }
                let names: Vec<_> = nodes.iter().map(|&n| builtin(n).unwrap()).collect();
                if let Some(&program) = installed.get(&names) {
                    groups.push(Group { nodes, program });
                    continue;
                }
                if self.0.len() >= 128 {
                    self.0.clear();
                }
                let program = self.0.entry(names.clone()).or_insert_with_key(|names| {
                    let shaders: Vec<_> = nodes.iter().map(|&n| &programs[specs[n].program].node).collect();
                    let shader = ShaderNode::fused(names, &shaders)?;
                    Program::new(device, shader).ok()
                });
                // Unsupported backend or a changed built-in: use the original passes.
                if let Some(program) = program {
                    installed.insert(names, programs.len());
                    groups.push(Group { nodes, program: programs.len() });
                    programs.push(program.clone());
                }
            }
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BUILTINS;

    #[test]
    fn fused_builtin_stages_validate() {
        for head in ["gradient", "transform", "kaleido", "blur", "lumablur", "crop", "color", "levels", "opacity", "channels", "key"] {
            let names = [head, "color", "channels", "opacity", "levels", "key", "color", "output"];
            let shaders = names.map(|id| ShaderNode::parse(BUILTINS.iter().find(|b| b.0 == id).unwrap().1).unwrap());
            let fused = ShaderNode::fused(&names, &shaders.each_ref()).unwrap();
            fused.validate().unwrap_or_else(|e| panic!("{head}: {e}"));
        }
    }
}
