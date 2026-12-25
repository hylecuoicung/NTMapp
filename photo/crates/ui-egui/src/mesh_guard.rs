//! NTMapp: a mesh with points but no triangles is dropped before a pass's shapes are drawn.
//!
//! egui keeps such a mesh as something to paint, and its wgpu renderer then binds an empty index buffer, which panics
//! ("buffer slice can not be empty") and closes the program. The pinned framework makes one for a picture mapped through
//! a plane it lies wholly off: Vanishing Point's pasted image dragged off its plane (upstream issue #25016, fixed there
//! in the framework itself). There is nothing to draw, so nothing is lost.

use egui::{FullOutput, Shape};

/// The egui plugin that drops meshes without triangles from every pass's output, in every window.
pub(crate) struct MeshGuard;

impl egui::Plugin for MeshGuard {
    fn debug_name(&self) -> &'static str {
        "MeshGuard"
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut FullOutput) {
        output.shapes.retain(|s| !matches!(&s.shape, Shape::Mesh(mesh) if mesh.indices.is_empty()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::Vertex;
    use egui::{Color32, Mesh, TextureId, pos2};

    /// The points of a 10 × 10 square at `x`, with its two triangles or without.
    fn square(x: f32, triangles: bool) -> Shape {
        let mut mesh = Mesh::with_texture(TextureId::User(7));
        for (dx, dy) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)] {
            mesh.vertices.push(Vertex { pos: pos2(x + dx, dy), uv: pos2(dx / 10.0, dy / 10.0), color: Color32::WHITE });
        }
        if triangles {
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
        }
        Shape::mesh(mesh)
    }

    /// How many triangles and points each mesh of a pass that paints both squares has.
    fn meshes(ctx: &egui::Context) -> Vec<(usize, usize)> {
        let output = crate::testing::run_ui(ctx, egui::RawInput::default(), |ui| {
            ui.painter().add(square(0.0, false));
            ui.painter().add(square(20.0, true));
        });
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Mesh(mesh) => Some((mesh.indices.len() / 3, mesh.vertices.len())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_mesh_without_triangles_never_reaches_the_renderer() {
        let ctx = egui::Context::default();
        assert_eq!(meshes(&ctx), [(0, 4), (2, 4)], "egui passes the empty mesh on");
        ctx.add_plugin(MeshGuard);
        assert_eq!(meshes(&ctx), [(2, 4)], "the guard drops it and keeps the other");
    }

    #[test]
    fn the_app_installs_the_guard() {
        let app = crate::PhotocraftApp::new(photocraft_engine::Session::new(), crate::Services::default());
        assert!(app.ctx().plugin_opt::<MeshGuard>().is_some());
    }
}
