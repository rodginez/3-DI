//! Linguagem de cena (contrato entre a IA e o programa): tipos, JSON Schema,
//! validação e avaliação para um sólido.

use crate::geometry::csg::Solid;
use crate::geometry::primitives;
use crate::geometry::triangulate::{has_self_intersection, signed_area};
use crate::geometry::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Box,
    Cylinder,
    Sphere,
    Torus,
    Extrude,
    Revolve,
    Union,
    Difference,
    Intersection,
    Group,
    /// Malha importada de um arquivo STL/3MF (ver `Scene::sources`).
    Mesh,
}

impl Op {
    pub const ALL: [Op; 10] = [
        Op::Box,
        Op::Cylinder,
        Op::Sphere,
        Op::Torus,
        Op::Extrude,
        Op::Revolve,
        Op::Union,
        Op::Difference,
        Op::Intersection,
        Op::Group,
    ];
    fn name(self) -> &'static str {
        match self {
            Op::Box => "box",
            Op::Cylinder => "cylinder",
            Op::Sphere => "sphere",
            Op::Torus => "torus",
            Op::Extrude => "extrude",
            Op::Revolve => "revolve",
            Op::Union => "union",
            Op::Difference => "difference",
            Op::Intersection => "intersection",
            Op::Group => "group",
            Op::Mesh => "mesh",
        }
    }
    fn is_boolean(self) -> bool {
        matches!(self, Op::Union | Op::Difference | Op::Intersection | Op::Group)
    }
}

fn one() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub op: Op,
    #[serde(default)]
    pub dims: Vec<f64>,
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default)]
    pub center: bool,
    #[serde(default)]
    pub translate: [f64; 3],
    #[serde(default)]
    pub rotate: [f64; 3],
    #[serde(default = "one")]
    pub scale: [f64; 3],
    /// Para op = "mesh": nome da malha importada (chave de `Scene::sources`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mesh: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub root: String,
    pub nodes: Vec<Node>,
    /// Malhas importadas: nome → arquivo STL/3MF de origem. Não faz parte do que a IA
    /// gera; é preservado pelo programa entre edições.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, String>,
}

/// Malhas importadas já carregadas (nome → sólido normalizado).
pub type MeshLib = HashMap<String, Solid>;

impl Scene {
    /// Cópia sem os caminhos de arquivos locais, para enviar à IA.
    pub fn for_ai(&self) -> Scene {
        Scene { sources: BTreeMap::new(), ..self.clone() }
    }

    /// Cena inicial de um modelo importado: um único nó "mesh".
    pub fn from_import(name: &str, description: &str, source: &str) -> Scene {
        Scene {
            name: name.to_string(),
            description: description.to_string(),
            root: "original".into(),
            nodes: vec![Node {
                id: "original".into(),
                op: Op::Mesh,
                dims: vec![],
                points: vec![],
                children: vec![],
                center: false,
                translate: [0.0; 3],
                rotate: [0.0; 3],
                scale: [1.0; 3],
                mesh: "original".into(),
            }],
            sources: BTreeMap::from([("original".to_string(), source.to_string())]),
        }
    }
}

/// JSON Schema da cena. Plano (sem recursão) e sem restrições numéricas,
/// para ser compatível com a saída estruturada dos provedores. Com `with_mesh`,
/// inclui a operação "mesh" e o campo "mesh" (malhas importadas).
pub fn json_schema(with_mesh: bool) -> Value {
    let vec3 = json!({"type": "array", "items": {"type": "number"}});
    let ops: Vec<&str> = Op::ALL.iter().map(|o| o.name()).chain(with_mesh.then_some("mesh")).collect();
    let mut schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["name", "description", "root", "nodes"],
        "properties": {
            "name": {"type": "string", "description": "Short snake_case file name for the model"},
            "description": {"type": "string", "description": "One or two sentences describing the model and its key dimensions"},
            "root": {"type": "string", "description": "id of the node that is the final object"},
            "nodes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "op", "dims", "points", "children", "center", "translate", "rotate", "scale"],
                    "properties": {
                        "id": {"type": "string"},
                        "op": {"type": "string", "enum": ops},
                        "dims": {"type": "array", "items": {"type": "number"}},
                        "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}}},
                        "children": {"type": "array", "items": {"type": "string"}},
                        "center": {"type": "boolean"},
                        "translate": vec3,
                        "rotate": vec3,
                        "scale": vec3
                    }
                }
            }
        }
    });
    if with_mesh {
        let item = &mut schema["properties"]["nodes"]["items"];
        item["properties"]["mesh"] = json!({"type": "string", "description": "for op mesh: name of the imported mesh; empty string for every other op"});
        item["required"].as_array_mut().expect("lista").push(json!("mesh"));
    }
    schema
}

/// Resultado da validação estrutural.
#[derive(Debug, Default)]
pub struct Validation {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Scene {
    pub fn validate(&self) -> Validation {
        let mut v = Validation::default();
        let mut by_id: HashMap<&str, &Node> = HashMap::new();
        for n in &self.nodes {
            if n.id.trim().is_empty() {
                v.errors.push("a node has an empty id".into());
            }
            if by_id.insert(n.id.as_str(), n).is_some() {
                v.errors.push(format!("duplicate node id '{}'", n.id));
            }
        }
        if !by_id.contains_key(self.root.as_str()) {
            v.errors.push(format!("root '{}' does not match any node id", self.root));
        }
        for n in &self.nodes {
            validate_node(n, &by_id, &mut v.errors);
            if n.op == Op::Mesh && !self.sources.contains_key(&n.mesh) {
                let available: Vec<&str> = self.sources.keys().map(String::as_str).collect();
                v.errors.push(if available.is_empty() {
                    format!("node '{}' (mesh): there are no imported meshes in this scene", n.id)
                } else {
                    format!("node '{}' (mesh): unknown mesh '{}'; available: {}", n.id, n.mesh, available.join(", "))
                });
            }
        }
        if !v.errors.is_empty() {
            return v;
        }
        // Ciclos e nós inalcançáveis.
        let mut state: HashMap<&str, u8> = HashMap::new(); // 1 = visitando, 2 = concluído
        fn dfs<'a>(
            id: &'a str,
            by_id: &HashMap<&'a str, &'a Node>,
            state: &mut HashMap<&'a str, u8>,
            errors: &mut Vec<String>,
        ) {
            match state.get(id) {
                Some(1) => {
                    errors.push(format!("cycle detected through node '{id}'"));
                    return;
                }
                Some(_) => return,
                None => {}
            }
            state.insert(id, 1);
            for c in &by_id[id].children {
                dfs(c.as_str(), by_id, state, errors);
            }
            state.insert(id, 2);
        }
        dfs(self.root.as_str(), &by_id, &mut state, &mut v.errors);
        let unused: Vec<&str> = self.nodes.iter().map(|n| n.id.as_str()).filter(|id| !state.contains_key(id)).collect();
        if !unused.is_empty() {
            v.warnings.push(format!("nodes not reachable from root (ignored): {}", unused.join(", ")));
        }
        v
    }

    /// Avalia a cena a partir de `root`. Deve ser chamada após `validate` sem erros.
    pub fn evaluate(&self, segments: usize, meshes: &MeshLib) -> Result<Solid, String> {
        let by_id: HashMap<&str, &Node> = self.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut visiting = HashSet::new();
        let ctx = EvalCtx { by_id: &by_id, segments, meshes };
        eval_node(&self.root, &ctx, &mut visiting)
    }

    pub fn uses_meshes(&self) -> bool {
        !self.sources.is_empty()
    }
}

fn validate_node(n: &Node, by_id: &HashMap<&str, &Node>, errors: &mut Vec<String>) {
    let id = &n.id;
    let mut err = |m: String| errors.push(format!("node '{id}' ({}): {m}", n.op.name()));
    let all_finite = n.dims.iter().chain(n.points.iter().flatten()).chain(&n.translate).chain(&n.rotate).chain(&n.scale).all(|x| x.is_finite());
    if !all_finite {
        err("contains non-finite numbers".into());
        return;
    }
    if n.scale.iter().any(|s| s.abs() < 1e-9) {
        err("scale components must be non-zero".into());
    }
    let d = &n.dims;
    match n.op {
        Op::Box => {
            if d.len() != 3 || d.iter().any(|x| *x <= 0.0) {
                err(format!("dims must be [x, y, z] with all values > 0, got {d:?}"));
            }
        }
        Op::Cylinder => {
            if d.len() != 3 || d[2] <= 0.0 || d[0] < 0.0 || d[1] < 0.0 || (d[0] == 0.0 && d[1] == 0.0) {
                err(format!("dims must be [r_bottom, r_top, height]; height > 0, radii >= 0 and not both 0, got {d:?}"));
            }
        }
        Op::Sphere => {
            if d.len() != 1 || d[0] <= 0.0 {
                err(format!("dims must be [radius] with radius > 0, got {d:?}"));
            }
        }
        Op::Torus => {
            if d.len() != 2 || d[1] <= 0.0 || d[0] <= d[1] {
                err(format!("dims must be [major_radius, minor_radius] with major > minor > 0, got {d:?}"));
            }
        }
        Op::Extrude => {
            let ok = match d.len() {
                1 => d[0] > 0.0,
                3 => d[0] > 0.0 && d[2] >= 0.0,
                _ => false,
            };
            if !ok {
                err(format!("dims must be [height] or [height, twist_deg, top_scale] with height > 0 and top_scale >= 0, got {d:?}"));
            }
            validate_profile(&n.points, false, &mut err);
        }
        Op::Revolve => {
            if !(d.is_empty() || (d.len() == 1 && d[0] > 0.0 && d[0] <= 360.0)) {
                err(format!("dims must be [] or [angle_deg] with 0 < angle <= 360, got {d:?}"));
            }
            validate_profile(&n.points, true, &mut err);
        }
        Op::Union | Op::Difference | Op::Intersection | Op::Group => {}
        Op::Mesh => {
            if !d.is_empty() {
                err(format!("dims must be [] for mesh, got {d:?}"));
            }
        }
    }
    if n.op.is_boolean() {
        if n.children.is_empty() {
            err("boolean/group nodes need at least one child".into());
        }
        if n.op == Op::Difference && n.children.len() < 2 {
            err("difference needs at least two children (base, then cutters)".into());
        }
        for c in &n.children {
            if !by_id.contains_key(c.as_str()) {
                err(format!("child '{c}' does not exist"));
            }
            if c == id {
                err("node lists itself as a child".into());
            }
        }
    } else {
        if !n.children.is_empty() {
            err("primitives must have an empty children list".into());
        }
        if !matches!(n.op, Op::Extrude | Op::Revolve) && !n.points.is_empty() {
            err("points must be empty for this op".into());
        }
    }
}

fn validate_profile(points: &[[f64; 2]], revolve: bool, err: &mut impl FnMut(String)) {
    if points.len() < 3 {
        err(format!("points must contain at least 3 [x, y] pairs, got {}", points.len()));
        return;
    }
    if signed_area(points).abs() < 1e-6 {
        err("profile polygon has zero area".into());
    }
    if has_self_intersection(points) {
        err("profile polygon self-intersects; list points in order around the outline".into());
    }
    if revolve && points.iter().any(|p| p[0] < 0.0) {
        err("revolve profile must have x (radius) >= 0 for every point".into());
    }
}

struct EvalCtx<'a> {
    by_id: &'a HashMap<&'a str, &'a Node>,
    segments: usize,
    meshes: &'a MeshLib,
}

fn eval_node<'a>(id: &'a str, ctx: &EvalCtx<'a>, visiting: &mut HashSet<&'a str>) -> Result<Solid, String> {
    let segments = ctx.segments;
    let n = ctx.by_id.get(id).ok_or_else(|| format!("unknown node '{id}'"))?;
    if !visiting.insert(id) {
        return Err(format!("cycle detected through node '{id}'"));
    }
    let d = &n.dims;
    let err = |m: String| format!("node '{id}': {m}");
    let mut children = || -> Result<Vec<Solid>, String> {
        n.children.iter().map(|c| eval_node(c.as_str(), ctx, visiting)).collect()
    };
    let solid = match n.op {
        Op::Box => primitives::cuboid(Vec3::new(d[0], d[1], d[2]), n.center),
        Op::Cylinder => primitives::cylinder(d[0], d[1], d[2], n.center, segments),
        Op::Sphere => primitives::sphere(d[0], segments),
        Op::Torus => primitives::torus(d[0], d[1], segments),
        Op::Extrude => {
            let (twist, scale) = if d.len() == 3 { (d[1], d[2]) } else { (0.0, 1.0) };
            primitives::extrude(&n.points, d[0], twist, scale, n.center, segments).map_err(err)?
        }
        Op::Revolve => {
            let angle = d.first().copied().unwrap_or(360.0);
            primitives::revolve(&n.points, angle, segments).map_err(err)?
        }
        Op::Mesh => ctx.meshes.get(&n.mesh).cloned().ok_or_else(|| err(format!("imported mesh '{}' is not loaded", n.mesh)))?,
        Op::Union | Op::Group => union_all(children()?),
        Op::Difference => {
            let mut it = children()?.into_iter();
            let base = it.next().unwrap_or_default();
            if base.is_empty() {
                return Err(err("the first child (base) of the difference is empty".into()));
            }
            let cutters = union_all(it.collect());
            base.difference(cutters)
        }
        Op::Intersection => {
            let mut it = children()?.into_iter();
            let first = it.next().unwrap_or_default();
            it.fold(first, |acc, s| acc.intersection(s))
        }
    };
    visiting.remove(id);
    let m = Mat4::from_trs(
        Vec3::new(n.translate[0], n.translate[1], n.translate[2]),
        Vec3::new(n.rotate[0], n.rotate[1], n.rotate[2]),
        Vec3::new(n.scale[0], n.scale[1], n.scale[2]),
    );
    Ok(solid.transformed(&m))
}

/// União balanceada (pares), mais rápida e estável que a união sequencial.
fn union_all(mut solids: Vec<Solid>) -> Solid {
    solids.retain(|s| !s.is_empty());
    while solids.len() > 1 {
        let mut next = Vec::with_capacity(solids.len().div_ceil(2));
        let mut it = solids.into_iter();
        while let Some(a) = it.next() {
            next.push(match it.next() {
                Some(b) => a.union(b),
                None => a,
            });
        }
        solids = next;
    }
    solids.pop().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, op: Op, dims: Vec<f64>, children: &[&str]) -> Node {
        Node {
            id: id.into(),
            op,
            dims,
            points: vec![],
            children: children.iter().map(|s| s.to_string()).collect(),
            center: true,
            translate: [0.0; 3],
            rotate: [0.0; 3],
            scale: [1.0; 3],
            mesh: String::new(),
        }
    }

    #[test]
    fn detects_structural_errors() {
        let s = Scene {
            name: "t".into(),
            description: String::new(),
            root: "a".into(),
            nodes: vec![
                node("a", Op::Difference, vec![], &["b", "missing"]),
                node("b", Op::Box, vec![1.0, 0.0, 1.0], &[]),
                node("b", Op::Sphere, vec![1.0], &[]),
            ],
            sources: Default::default(),
        };
        let v = s.validate();
        let all = v.errors.join("\n");
        assert!(all.contains("duplicate node id 'b'"));
        assert!(all.contains("child 'missing' does not exist"));
        assert!(all.contains("dims must be [x, y, z]"));
    }

    #[test]
    fn detects_cycle() {
        let s = Scene {
            name: "t".into(),
            description: String::new(),
            root: "a".into(),
            nodes: vec![node("a", Op::Union, vec![], &["b"]), node("b", Op::Union, vec![], &["a"])],
            sources: Default::default(),
        };
        assert!(s.validate().errors.iter().any(|e| e.contains("cycle")));
    }

    #[test]
    fn lenient_parse_and_evaluate() {
        let json = r#"{"name":"x","root":"d","nodes":[
            {"id":"c","op":"box","dims":[10,10,10],"center":true},
            {"id":"h","op":"cylinder","dims":[2,2,20],"center":true},
            {"id":"d","op":"difference","children":["c","h"]}]}"#;
        let s: Scene = serde_json::from_str(json).unwrap();
        assert!(s.validate().errors.is_empty());
        let solid = s.evaluate(32, &MeshLib::new()).unwrap();
        assert!(!solid.is_empty());
    }

    #[test]
    fn schema_has_no_recursion() {
        let s = json_schema(false).to_string();
        assert!(!s.contains("$ref"));
        assert!(!s.contains("\"mesh\""));
        let m = json_schema(true);
        assert!(m["properties"]["nodes"]["items"]["required"].as_array().unwrap().contains(&json!("mesh")));
    }
}
