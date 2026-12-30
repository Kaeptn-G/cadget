//! Offscreen wgpu renderer: flat-shaded faces, edges and grid, 4× MSAA.
//!
//! Each Body keeps its own buffers on the GPU (shared vertex positions,
//! triangle indices and its edges), uploaded again only when its mesh
//! changes; per frame only the small overlay (Sketch Faces,
//! loose Edges, guides, grid) and one uniform per draw are uploaded.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Weak};

use cadget_core::section::{Section, SectionView};
use cadget_core::{Body, Color, EntityId, FaceMesh, Scene};
use egui_wgpu::wgpu;
use wgpu::util::DeviceExt;

use crate::Palette;
use crate::camera::Camera;
use crate::geometry::{
    BodyCache, BodyDraw, DrawUniform, FaceRanges, SceneGeometry, Vertex, body_geometry, cap_layers,
    section_before, section_geometry,
};

/// Format of the texture [`Renderer::render`] produces.
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;

const SHADER: &str = r#"
// light_dir.w is 1 if the viewer is on the side the section hides, else 0.
struct Uniforms { view_proj: mat4x4<f32>, light_dir: vec4<f32>, body_color: vec4<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;

struct Draw {
    model: mat4x4<f32>, tint: vec4<f32>, section: vec4<f32>, nearer: vec4<f32>, color: vec4<f32>,
};
@group(1) @binding(0) var<uniform> d: Draw;

// Height above the section plane; 0 without one. What lies within SECTION_EPS
// (mm) counts as on the plane: float32 positions are no better than that.
const SECTION_EPS: f32 = 1e-4;
fn height(world: vec3<f32>) -> f32 { return dot(world, d.section.xyz) - d.section.w; }

struct VIn { @location(0) pos: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) color: vec4<f32> };
struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
};

@vertex fn vs(v: VIn) -> VOut {
    var o: VOut;
    let w = d.model * vec4<f32>(v.pos, 1.0);
    o.clip = u.view_proj * w;
    o.clip.z -= d.nearer.x * o.clip.w;
    o.world = w.xyz;
    var light = 1.0;
    var rgb = v.color.rgb;
    // Lines have no normal: they are not lit. (Only
    // the overlay uses this shader, unplaced, so `model` turns normals too.)
    if (length(v.normal) > 0.5) {
        let n = normalize((d.model * vec4<f32>(v.normal, 0.0)).xyz);
        light = 0.38 + 0.62 * abs(dot(n, u.light_dir.xyz));
        rgb = mix(rgb, d.tint.rgb, d.tint.a);
    } else if (d.tint.a > 0.0) {
        // A highlighted Body's edges take the highlight colour.
        rgb = d.tint.rgb;
    }
    o.color = vec4<f32>(rgb * light, v.color.a);
    return o;
}

@fragment fn fs(i: VOut) -> @location(0) vec4<f32> {
    if (height(i.world) > SECTION_EPS) { discard; }
    return i.color;
}

// Body Faces: positions only. A Face is flat, so the slope of the world
// position across the screen lies in its plane and gives its normal.
struct BOut { @builtin(position) clip: vec4<f32>, @location(0) world: vec3<f32> };

@vertex fn vs_body(@location(0) pos: vec3<f32>) -> BOut {
    var o: BOut;
    let w = d.model * vec4<f32>(pos, 1.0);
    o.clip = u.view_proj * w;
    o.world = w.xyz;
    return o;
}

@fragment fn fs_body(i: BOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let c = cross(dpdx(i.world), dpdy(i.world));
    let h = height(i.world);
    // A Face on the plane is shown only if its material is on the shown
    // side, so that it faces the hidden one.
    let away = any(d.section.xyz != vec3<f32>(0.0)) && front != (u.light_dir.w > 0.5);
    if (h > SECTION_EPS || (away && h > -SECTION_EPS)) { discard; }
    let n = c * inverseSqrt(max(dot(c, c), 1e-30));
    let light = 0.38 + 0.62 * abs(dot(n, u.light_dir.xyz));
    let own = mix(u.body_color.rgb, d.color.rgb, d.color.a);
    let rgb = mix(own, d.tint.rgb, d.tint.a);
    // Opacity in body_color.a: 1 normally, less when seeing through Bodies,
    // where highlighted Faces stay denser than the rest.
    let alpha = mix(u.body_color.a, 1.0, 0.5 * d.tint.a);
    return vec4<f32>(rgb * light, alpha);
}

// Edges behind a Face, when seeing through Bodies.
@fragment fn fs_hidden(i: VOut) -> @location(0) vec4<f32> {
    if (height(i.world) > SECTION_EPS) { discard; }
    return vec4<f32>(i.color.rgb, 0.35 * i.color.a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    light_dir: [f32; 4],
    body_color: [f32; 4],
}

/// One Body on the GPU.
struct BodyGpu {
    /// Vertex positions and triangle indices; `None` without triangles.
    faces_buf: Option<(wgpu::Buffer, wgpu::Buffer)>,
    /// The indices with each colour; `None` for that of the Body.
    runs: Vec<(Option<Color>, Range<u32>)>,
    lines: Option<(wgpu::Buffer, u32)>,
    faces: FaceRanges,
}

/// A draw prepared by [`Renderer::set_scene`]: which Body, which of its
/// indices, whether its lines too, and the offset of its uniform.
struct Draw {
    body: EntityId,
    indices: Range<u32>,
    lines: bool,
    offset: u32,
}

/// Uniform slot 0 is the identity, used by the grid, guides and other aids.
const OVERLAY_SLOT: u32 = 0;
/// Uniform slot 1 is the identity cut by the section, used by Sketch Faces
/// and loose Edges.
const SCENE_SLOT: u32 = 1;

/// How much nearer (in depth buffer units) cut material is drawn than that of
/// the Body around it; well above the rounding of float32 depths.
const CAP_LAYER: f32 = 2e-6;
/// Keeps deeply nested material from showing through what is in front of it.
const MAX_CAP_LAYER: u32 = 20;

/// The cut material of one Body as last built, for its mesh and plane.
struct Cap {
    mesh: Weak<FaceMesh>,
    section: Section,
    tri: Option<(wgpu::Buffer, u32)>,
    line: Option<(wgpu::Buffer, u32)>,
}

impl Cap {
    fn is_for(&self, b: &Body, section: &Section) -> bool {
        std::ptr::eq(self.mesh.as_ptr(), Arc::as_ptr(&b.mesh)) && self.section == *section
    }
}

struct Targets {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolved: wgpu::Texture,
    resolved_view: wgpu::TextureView,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    tri_pipeline: wgpu::RenderPipeline,
    body_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    /// Body Faces blended over what is behind them, without hiding it.
    glass_pipeline: wgpu::RenderPipeline,
    /// Body Faces into the depth buffer only, to tell hidden edges.
    depth_pipeline: wgpu::RenderPipeline,
    /// Only the parts of lines that lie behind a Face, faint.
    hidden_line_pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    tri: Option<(wgpu::Buffer, u32)>,
    line: Option<(wgpu::Buffer, u32)>,
    /// How many vertices of `line` a section cuts.
    scene_lines: u32,
    bodies: BodyCache<BodyGpu>,
    draws: Vec<Draw>,
    section: Option<SectionView>,
    /// Cut material to draw, per Body (more than one if a copy is shown),
    /// with the offset of its uniform.
    caps: HashMap<EntityId, Vec<(Cap, u32)>>,
    draw_layout: wgpu::BindGroupLayout,
    draw_stride: u32,
    /// Uniform buffer with room for this many draws, and its bind group.
    draw_slots: Option<(u32, wgpu::Buffer, wgpu::BindGroup)>,
    targets: Option<Targets>,
    palette: Palette,
    transparent: bool,
}

/// Opacity of a Body's Faces when seeing through Bodies.
const GLASS_ALPHA: f32 = 0.22;

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadget shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadget uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadget bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadget bind group"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadget draw bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<DrawUniform>() as u64
                    ),
                },
                count: None,
            }],
        });
        let align = device.limits().min_uniform_buffer_offset_alignment;
        let draw_stride = (std::mem::size_of::<DrawUniform>() as u32).div_ceil(align) * align;
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadget layout"),
            bind_group_layouts: &[Some(&bgl), Some(&draw_layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attrs,
        };
        let position_attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let position_layout = wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &position_attrs,
        };
        let pipeline =
            |topology,
             bias: wgpu::DepthBiasState,
             (vs, fs, layout): (&str, &str, &wgpu::VertexBufferLayout),
             (compare, write_depth, write_color): (wgpu::CompareFunction, bool, bool),
             label| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(vs),
                        compilation_options: Default::default(),
                        buffers: &[Some(layout.clone())],
                    },
                    primitive: wgpu::PrimitiveState {
                        topology,
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(write_depth),
                        depth_compare: Some(compare),
                        stencil: Default::default(),
                        bias,
                    }),
                    multisample: wgpu::MultisampleState {
                        count: SAMPLES,
                        ..Default::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: COLOR_FORMAT,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: if write_color {
                                wgpu::ColorWrites::ALL
                            } else {
                                wgpu::ColorWrites::empty()
                            },
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
        // Push faces slightly back so edges on them always win the depth test.
        let face_bias = wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 1.5,
            clamp: 0.0,
        };
        use wgpu::CompareFunction::{Greater, LessEqual};
        let solid = (LessEqual, true, true);
        let mut renderer = Renderer {
            tri_pipeline: pipeline(
                wgpu::PrimitiveTopology::TriangleList,
                face_bias,
                ("vs", "fs", &vertex_layout),
                solid,
                "cadget faces",
            ),
            body_pipeline: pipeline(
                wgpu::PrimitiveTopology::TriangleList,
                face_bias,
                ("vs_body", "fs_body", &position_layout),
                solid,
                "cadget body faces",
            ),
            line_pipeline: pipeline(
                wgpu::PrimitiveTopology::LineList,
                Default::default(),
                ("vs", "fs", &vertex_layout),
                solid,
                "cadget lines",
            ),
            glass_pipeline: pipeline(
                wgpu::PrimitiveTopology::TriangleList,
                face_bias,
                ("vs_body", "fs_body", &position_layout),
                (LessEqual, false, true),
                "cadget transparent body faces",
            ),
            depth_pipeline: pipeline(
                wgpu::PrimitiveTopology::TriangleList,
                face_bias,
                ("vs_body", "fs_body", &position_layout),
                (LessEqual, true, false),
                "cadget body depth",
            ),
            hidden_line_pipeline: pipeline(
                wgpu::PrimitiveTopology::LineList,
                Default::default(),
                ("vs", "fs_hidden", &vertex_layout),
                (Greater, false, true),
                "cadget hidden lines",
            ),
            device: device.clone(),
            queue: queue.clone(),
            uniforms,
            bind_group,
            tri: None,
            line: None,
            scene_lines: 0,
            bodies: BodyCache::default(),
            draws: Vec::new(),
            section: None,
            caps: HashMap::new(),
            draw_layout,
            draw_stride,
            draw_slots: None,
            targets: None,
            palette: Palette::default(),
            transparent: false,
        };
        renderer.write_draw_uniforms(&[DrawUniform::IDENTITY; 2]);
        renderer
    }

    /// Sets the colours to draw with. Body edges are part of each Body's
    /// buffers, so a new palette rebuilds them on the next [`Self::set_scene`].
    pub fn set_palette(&mut self, palette: Palette) {
        if palette != self.palette {
            self.palette = palette;
            self.bodies = BodyCache::default();
            self.caps.clear();
        }
    }

    /// Whether to see through Bodies: their Faces turn to glass and the edges
    /// behind them show faintly. The blending order is the drawing order, not
    /// the depth, so it stays the same while the camera moves.
    pub fn set_transparent(&mut self, on: bool) {
        if on != self.transparent {
            self.transparent = on;
            // Body edges carry their colour.
            if self.palette.edge != self.palette.glass_edge || self.bodies.any_dark() {
                self.bodies = BodyCache::default();
            }
        }
    }

    /// Hides what lies on the side of the plane its normal points to and fills
    /// the material it cuts, of the Bodies `section` opens. Takes effect with the next [`Self::set_scene`].
    pub fn set_section(&mut self, section: Option<SectionView>) {
        self.section = section;
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Sets what the next [`Self::render`] draws: the Bodies of `scene` as
    /// `draws` describes, and `overlay` as it is. Uploads the vertices of
    /// Bodies whose mesh changed and forgets Bodies no draw names. Returns
    /// how many Bodies were uploaded.
    pub fn set_scene(
        &mut self,
        scene: &Scene,
        draws: &[BodyDraw],
        overlay: &SceneGeometry,
    ) -> usize {
        self.tri = upload(&self.device, &overlay.triangles, "cadget triangles");
        self.line = upload(&self.device, &overlay.lines, "cadget lines");
        self.scene_lines = overlay.scene_lines as u32;

        let named: HashSet<EntityId> = draws.iter().map(|d| d.body).collect();
        let device = &self.device;
        let mut palette = self.palette;
        if self.transparent {
            palette.edge = palette.glass_edge;
            palette.edge_on_dark = palette.glass_edge;
        }
        let built = self
            .bodies
            .sync(scene.bodies.iter().filter(|b| named.contains(&b.id)), |b| {
                let g = body_geometry(b, &palette);
                let buffer = |data: &[u8], usage, label| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(label),
                        contents: data,
                        usage,
                    })
                };
                BodyGpu {
                    faces_buf: (!g.indices.is_empty()).then(|| {
                        (
                            buffer(
                                bytemuck::cast_slice(&g.positions),
                                wgpu::BufferUsages::VERTEX,
                                "cadget body positions",
                            ),
                            buffer(
                                bytemuck::cast_slice(&g.indices),
                                wgpu::BufferUsages::INDEX,
                                "cadget body indices",
                            ),
                        )
                    }),
                    runs: g.runs,
                    lines: upload(device, &g.lines, "cadget body lines"),
                    faces: g.faces,
                }
            });

        let section = self.section.clone();
        let mut uniforms = vec![
            DrawUniform::IDENTITY,
            DrawUniform::IDENTITY.cut_by(section.as_ref().and_then(SectionView::of_sketch)),
        ];
        self.draws.clear();
        // Uniforms of cut material to be layered, with their Bodies.
        let mut cut: Vec<(usize, &Body)> = Vec::new();
        let mut old_caps = std::mem::take(&mut self.caps);
        for d in draws {
            let Some(gpu) = self.bodies.get(d.body) else {
                continue;
            };
            let section = section.as_ref().and_then(|s| s.of_body(d.body));
            let color = scene.body(d.body).and_then(|b| b.color);
            let runs: Vec<(Option<Color>, Range<u32>)> = match d.face {
                Some(f) => {
                    let of_face = gpu.faces.get(f).unwrap_or(0..0);
                    let run = gpu.runs.iter().find(|(_, r)| r.contains(&of_face.start));
                    vec![(run.and_then(|(c, _)| *c), of_face)]
                }
                None => gpu.runs.clone(),
            };
            for (i, (own, indices)) in runs.into_iter().enumerate() {
                self.draws.push(Draw {
                    body: d.body,
                    indices,
                    lines: d.face.is_none() && i == 0,
                    offset: uniforms.len() as u32 * self.draw_stride,
                });
                let uniform = DrawUniform::of(d).colored(own.or(color));
                uniforms.push(uniform.cut_by(section));
            }
            if d.face.is_none()
                && let Some(s) = section
                && let Some(s) = section_before(s, d.model)
                && let Some(b) = scene.body(d.body)
            {
                let cached = old_caps.get_mut(&b.id).and_then(|caps| {
                    let i = caps.iter().position(|(c, _)| c.is_for(b, &s))?;
                    Some(caps.swap_remove(i).0)
                });
                let cap = cached.unwrap_or_else(|| {
                    let g = section_geometry(b, &s, &self.palette);
                    Cap {
                        mesh: Arc::downgrade(&b.mesh),
                        section: s,
                        tri: upload(&self.device, &g.triangles, "cadget section faces"),
                        line: upload(&self.device, &g.lines, "cadget section outlines"),
                    }
                });
                let offset = uniforms.len() as u32 * self.draw_stride;
                if cap.tri.is_some() {
                    cut.push((uniforms.len(), b));
                }
                self.caps.entry(b.id).or_default().push((cap, offset));
                uniforms.push(DrawUniform::of(d));
            }
        }
        let mut bodies: Vec<&Body> = cut.iter().map(|(_, b)| *b).collect();
        bodies.sort_by_key(|b| b.id);
        bodies.dedup_by_key(|b| b.id);
        let layers = cap_layers(&bodies);
        for (i, b) in cut {
            uniforms[i].nearer[0] = layers[&b.id].min(MAX_CAP_LAYER) as f32 * CAP_LAYER;
        }
        self.write_draw_uniforms(&uniforms);
        built
    }

    /// Writes one uniform per draw slot, growing the buffer when needed.
    fn write_draw_uniforms(&mut self, uniforms: &[DrawUniform]) {
        let n = uniforms.len() as u32;
        if self.draw_slots.as_ref().is_none_or(|(cap, _, _)| *cap < n) {
            let cap = n.next_power_of_two().max(16);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cadget draw uniforms"),
                size: cap as u64 * self.draw_stride as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cadget draw bind group"),
                layout: &self.draw_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<DrawUniform>() as u64),
                    }),
                }],
            });
            self.draw_slots = Some((cap, buffer, group));
        }
        let stride = self.draw_stride as usize;
        let mut bytes = vec![0u8; uniforms.len() * stride];
        for (i, u) in uniforms.iter().enumerate() {
            bytes[i * stride..i * stride + std::mem::size_of::<DrawUniform>()]
                .copy_from_slice(bytemuck::bytes_of(u));
        }
        let (_, buffer, _) = self.draw_slots.as_ref().expect("created above");
        self.queue.write_buffer(buffer, 0, &bytes);
    }

    fn ensure_targets(&mut self, size: [u32; 2]) -> bool {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let tex = |format, samples, usage, label| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attach = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let resolved = tex(
            COLOR_FORMAT,
            1,
            attach | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            "cadget color",
        );
        self.targets = Some(Targets {
            size,
            msaa: tex(COLOR_FORMAT, SAMPLES, attach, "cadget msaa")
                .create_view(&Default::default()),
            depth: tex(DEPTH_FORMAT, SAMPLES, attach, "cadget depth")
                .create_view(&Default::default()),
            resolved_view: resolved.create_view(&Default::default()),
            resolved,
        });
        true
    }

    /// Renders the current geometry. Returns true if the output texture was
    /// (re)created, so callers holding a view of it must refresh it.
    pub fn render(&mut self, camera: &Camera, size: [u32; 2]) -> bool {
        let size = [size[0].max(1), size[1].max(1)];
        let recreated = self.ensure_targets(size);
        let aspect = size[0] as f64 / size[1] as f64;
        // Key light from above and to the right of the viewer, so top, front and
        // side faces get clearly different shades.
        let view_dir = (camera.eye() - camera.target).normalize();
        let right = glam::DVec3::Z.cross(view_dir).normalize_or(glam::DVec3::X);
        let light = view_dir * 0.6 + glam::DVec3::Z * 0.9 + right * 0.45;
        let above = self.section.as_ref().is_some_and(|s| match camera.ortho {
            true => view_dir.dot(s.plane.normal) > 0.0,
            false => s.plane.height(camera.eye()) > 0.0,
        });
        let above = f32::from(u8::from(above));
        let u = Uniforms {
            view_proj: camera.view_proj(aspect).as_mat4().to_cols_array_2d(),
            light_dir: light.normalize().as_vec3().extend(above).to_array(),
            body_color: {
                let [r, g, b, a] = self.palette.body;
                [r, g, b, if self.transparent { GLASS_ALPHA } else { a }]
            },
        };
        self.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
        let t = self.targets.as_ref().expect("ensured");
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadget pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(&t.resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear({
                            let [r, g, b, a] = self.palette.background.map(f64::from);
                            wgpu::Color { r, g, b, a }
                        }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            let (_, _, draw_group) = self.draw_slots.as_ref().expect("created in new");
            pass.set_pipeline(&self.tri_pipeline);
            if let Some((buf, n)) = &self.tri {
                pass.set_bind_group(1, draw_group, &[SCENE_SLOT * self.draw_stride]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..*n, 0..1);
            }
            for (cap, offset) in self.caps.values().flatten() {
                if let Some((buf, n)) = &cap.tri {
                    pass.set_bind_group(1, draw_group, &[*offset]);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*n, 0..1);
                }
            }
            // Face draws come after their Body's and win the depth test (LessEqual).
            let faces = |pass: &mut wgpu::RenderPass<'_>, pipeline| {
                pass.set_pipeline(pipeline);
                for d in &self.draws {
                    let gpu = self.bodies.get(d.body).expect("synced in set_scene");
                    if let Some((positions, indices)) = &gpu.faces_buf
                        && !d.indices.is_empty()
                    {
                        pass.set_bind_group(1, draw_group, &[d.offset]);
                        pass.set_vertex_buffer(0, positions.slice(..));
                        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(d.indices.clone(), 0, 0..1);
                    }
                }
            };
            let overlay_lines = |pass: &mut wgpu::RenderPass<'_>| {
                if let Some((buf, n)) = &self.line {
                    pass.set_pipeline(&self.line_pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.set_bind_group(1, draw_group, &[SCENE_SLOT * self.draw_stride]);
                    pass.draw(0..self.scene_lines, 0..1);
                    pass.set_bind_group(1, draw_group, &[OVERLAY_SLOT * self.draw_stride]);
                    pass.draw(self.scene_lines..*n, 0..1);
                }
            };
            let body_lines = |pass: &mut wgpu::RenderPass<'_>, pipeline| {
                pass.set_pipeline(pipeline);
                for d in self.draws.iter().filter(|d| d.lines) {
                    let gpu = self.bodies.get(d.body).expect("synced in set_scene");
                    if let Some((buf, n)) = &gpu.lines {
                        pass.set_bind_group(1, draw_group, &[d.offset]);
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..*n, 0..1);
                    }
                }
            };
            if self.transparent {
                // What lies behind or inside the Bodies first, then the glass over it.
                overlay_lines(&mut pass);
                faces(&mut pass, &self.glass_pipeline);
                faces(&mut pass, &self.depth_pipeline);
                body_lines(&mut pass, &self.hidden_line_pipeline);
            } else {
                faces(&mut pass, &self.body_pipeline);
                overlay_lines(&mut pass);
            }
            body_lines(&mut pass, &self.line_pipeline);
            for (cap, offset) in self.caps.values().flatten() {
                if let Some((buf, n)) = &cap.line {
                    pass.set_bind_group(1, draw_group, &[*offset]);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    pass.draw(0..*n, 0..1);
                }
            }
        }
        self.queue.submit([enc.finish()]);
        recreated
    }

    /// The texture the last [`Self::render`] produced.
    pub fn output_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.resolved_view)
    }

    pub fn output_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| &t.resolved)
    }
}

fn upload(device: &wgpu::Device, data: &[Vertex], label: &str) -> Option<(wgpu::Buffer, u32)> {
    (!data.is_empty()).then(|| {
        let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(data),
            usage: wgpu::BufferUsages::VERTEX,
        });
        (buf, data.len() as u32)
    })
}
