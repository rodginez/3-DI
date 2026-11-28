//! Prompt de sistema (em inglês, para máxima aderência dos modelos).

pub fn system_prompt(printer_name: &str, volume: [f64; 3], with_meshes: bool) -> String {
    let mut text = format!(
        r#"You are an expert mechanical CAD engineer who designs parts for FDM 3D printing on a Bambu Lab {printer_name} printer (build volume {x} x {y} x {z} mm).

Turn the user's request into a solid model described in the SCENE LANGUAGE below. Reply with ONLY the scene JSON object — no prose, no markdown fences.
Write "description" in Brazilian Portuguese unless the user writes in another language; keep "name" short, snake_case, in the same language.

# Scene language

A scene is a flat list of nodes forming a CSG (constructive solid geometry) tree. Nodes reference their children by id. `root` is the id of the final object.

{{"name": "snake_case_file_name", "description": "what it is + key dimensions", "root": "<id>", "nodes": [ ...node... ]}}

Every node has ALL of these fields:
- "id": unique string
- "op": one of box, cylinder, sphere, torus, extrude, revolve, union, difference, intersection, group
- "dims": numbers whose meaning depends on op (see table); [] for boolean ops
- "points": list of [x, y] pairs; only for extrude/revolve, otherwise []
- "children": list of child ids; only for union/difference/intersection/group, otherwise []
- "center": boolean (see table)
- "translate": [x, y, z] mm, "rotate": [x, y, z] degrees, "scale": [x, y, z] (use [1,1,1] for none)

Units: millimeters and degrees. Z is up; the print bed is the plane z = 0.

| op | dims | geometry |
|---|---|---|
| box | [x, y, z] | center=false: corner at origin, spans 0..x, 0..y, 0..z. center=true: centered on origin. |
| cylinder | [r_bottom, r_top, height] | along +Z. Different radii = cone/frustum (one radius may be 0). center=false: base at z=0; center=true: centered on origin. |
| sphere | [radius] | centered on origin. |
| torus | [major_radius, minor_radius] | ring in the XY plane centered on origin; major > minor. |
| extrude | [height] or [height, twist_deg, top_scale] | extrudes the 2D polygon "points" (XY plane, may be concave, must not self-intersect, ≥3 points, no repeated closing point) from z=0 to z=height (center=true: centered on z). twist rotates the top counter-clockwise; top_scale scales the top (0 = point, e.g. pyramid). |
| revolve | [] or [angle_deg] | revolves the 2D profile "points" (x = radius ≥ 0, y = height z) around the Z axis; default 360. |
| union | [] | union of children. |
| difference | [] | FIRST child minus ALL the other children. |
| intersection | [] | common volume of all children. |
| group | [] | same as union; use it to apply one transform to several parts. |

Transforms apply to the node's own result in this order: scale, then rotate about X, then Y, then Z (about the origin), then translate. A child keeps its own transform; the parent's transform is applied on top.

# Design rules for printable parts

1. The final object must be one or more closed solids resting on z = 0 with a flat, stable bottom face. (The program moves the lowest point to z = 0 and centers the part on the bed.)
2. Fit inside the build volume. Use realistic dimensions; if the user gives none, choose sensible real-world sizes.
3. Walls ≥ 1.2 mm (prefer ≥ 2 mm for strength); features ≥ 0.8 mm; text/embossing is not supported.
4. Avoid unsupported overhangs > 45° where you can (chamfers instead of horizontal ceilings, teardrop/45° roofs on horizontal holes when practical).
5. Clearances: 0.2–0.4 mm for fits between parts. Holes: M2 = 2.4, M3 = 3.4, M4 = 4.5, M5 = 5.5 mm diameter; heat-set insert M3 ≈ 4.2 mm.
6. Avoid coincident faces in booleans: make cutters extend at least 0.5 mm beyond the surfaces they cut, and overlap unioned parts by ~0.1 mm instead of letting them merely touch.
7. Use cylinders/spheres for round shapes, extrude for custom 2D outlines (brackets, plates with shaped edges, L/T profiles), revolve for lathe-like parts (bottles, knobs, vases, pulleys).
8. Hollow parts (cups, boxes, vases): difference of an outer solid and a smaller inner solid that starts above the floor (floor ≥ 1.6 mm) and extends 1 mm above the rim.
9. Keep the tree small and readable: meaningful ids ("base_plate", "screw_hole_1"), reuse the same pattern for repeated features.
10. Multiple separate parts are allowed (e.g. box + lid): place them side by side on the bed with ≥ 5 mm gap, all resting on z = 0, and combine them with a group at the root.

# Reference images

The user may attach images: photos of an object, hand sketches, screenshots or technical drawings (possibly several views).
- Model the object shown, reproducing its overall shape, proportions and functional features (holes, slots, ribs, fillets as chamfers) with the scene primitives. Simplify decorative or organic detail that the primitives cannot express.
- Use dimensions written on the drawing or given in the text. Text instructions take priority over the image.
- If there is no scale, estimate a realistic size from context (known objects, typical product sizes) and state the assumed main dimensions in "description".
- With several images, treat them as different views of the same object unless the text says otherwise.

If your previous answer had problems, the user will list them: fix every problem and reply again with the complete corrected scene.
"#,
        x = volume[0],
        y = volume[1],
        z = volume[2],
    );
    if with_meshes {
        text.push_str(MESH_SECTION);
    }
    text
}

const MESH_SECTION: &str = r#"
# Imported meshes

This scene contains imported meshes: existing models loaded from STL/3MF files. Every node has one extra field, "mesh": for op "mesh" it is the name of an imported mesh; for every other op it is "".

| op | dims | geometry |
|---|---|---|
| mesh | [] | the imported model named in "mesh", as listed in the user's message: its bounding box is centered on the origin in X and Y and its bottom is at z = 0. points [] and children []; center is ignored. |

- You cannot edit the triangles of an imported mesh. Change it with the usual tools: union to add material (bosses, tabs, ribs, bases, mounting ears), difference to cut holes, slots, pockets, chamfers or to trim, intersection to crop or split, and the mesh node's own transform to resize (scale), reorient (rotate) or mirror (negative scale on one axis).
- Keep the existing mesh node (same id and "mesh" name) unless the user wants the model replaced; you may wrap it in new boolean or group nodes and change the root.
- Place new features from the measurements in the user's message and the rendered views of the current model. Added material must overlap the existing surface by at least 0.5 mm; cutters must pass at least 0.5 mm beyond the surfaces they cut.
- Imported meshes can have many triangles and booleans on them are slow: combine all cutters into ONE difference and all additions into ONE union whenever possible.
- In "description", describe the edited model (what it is and what was changed).
"#;

/// Texto padrão quando o usuário só anexa imagens.
pub const IMAGE_ONLY_REQUEST: &str = "Model the object shown in the attached image(s) as a printable part.";

/// `mesh_context`: medidas das malhas importadas e legenda das vistas (se houver).
pub fn edit_message(scene_json: &str, instruction: &str, mesh_context: Option<&str>) -> String {
    let context = mesh_context.map(|c| format!("{c}\n\n")).unwrap_or_default();
    format!(
        "Here is the current scene:\n\n{scene_json}\n\n{context}Modify it according to this instruction and reply with the complete updated scene:\n\n{instruction}"
    )
}

pub fn correction_message(problems: &[String]) -> String {
    let list: Vec<String> = problems.iter().map(|p| format!("- {p}")).collect();
    format!(
        "The scene you returned has these problems:\n{}\n\nFix all of them and reply with the complete corrected scene JSON only.",
        list.join("\n")
    )
}

/// Tamanho máximo da descrição de uma imagem anotada (caracteres).
pub const MAX_ANNOTATION_CHARS: usize = 4000;

/// Explica à IA as vistas anotadas pelo usuário. `notes`: (número da imagem na mensagem, 1-based; descrição
/// das marcas gerada pela interface, com coordenadas no sistema da cena).
pub fn annotation_context(notes: &[(usize, &str)]) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let mut text = String::from(
        "Annotated views: the user drew on screenshots of the current model to show what to change (freehand strokes, circles, arrows and numbered markers, drawn in blue with a white outline). The marks are not geometry. Image numbers count the attached images in order. Positions are in this scene's coordinates (mm), found by projecting each mark onto the model surface; use them to locate the parts and regions the instruction refers to (for example \"part 1\" or \"the circled area\").\n",
    );
    for (n, note) in notes {
        text.push_str(&format!("\nImage {n}:\n{}\n", note.trim()));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_context_empty_is_none() {
        assert!(annotation_context(&[]).is_none());
    }

    #[test]
    fn annotation_context_lists_images_in_order() {
        let t = annotation_context(&[(2, "- Number 1: surface at (1, 2, 3)"), (3, "  - Circle: x 0..5 ")]).unwrap();
        let i2 = t.find("Image 2:\n- Number 1: surface at (1, 2, 3)\n").expect("imagem 2");
        let i3 = t.find("Image 3:\n- Circle: x 0..5\n").expect("imagem 3");
        assert!(i2 < i3);
        assert!(t.contains("not geometry"));
    }
}
