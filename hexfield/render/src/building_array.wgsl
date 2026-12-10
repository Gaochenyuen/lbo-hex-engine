#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
}

@group(2) @binding(100) var building_textures: texture_2d_array<f32>;
@group(2) @binding(101) var building_sampler: sampler;
@group(2) @binding(102) var<uniform> night_params: vec4<f32>;

fn hash21(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var tex = vec4<f32>(1.0, 1.0, 1.0, 1.0);

#ifdef VERTEX_UVS_A
#ifdef VERTEX_UVS_B
    let layer = i32(round(in.uv_b.x));
    tex = textureSample(building_textures, building_sampler, in.uv, layer);
    pbr_input.material.base_color = pbr_input.material.base_color * tex;
#endif
#endif

    // 黑夜专属建筑光影：冷月色基调 + 暗部细节保底 + 外墙稀疏暖色窗灯/门灯自发光。
    // 注意：PBR emissive 为物理辐射亮度单位，受主相机 Exposure(ev100=10.7) 缩放（约 /1800）。
    // 白天（night_params.x == 0）完全跳过，100% 保持原版白天渲染规则。
    if night_params.x > 0.5 {
        let is_wall = abs(in.world_normal.y) < 0.45;
        let luma = dot(tex.rgb, vec3<f32>(0.299, 0.587, 0.114));

        // 建筑主体在月光下适度去饱和并轻度偏冷，避免与月光/环境光蓝偏叠加导致灰瓦过蓝。
        let cooled = mix(vec3<f32>(luma), tex.rgb, 0.68) * vec3<f32>(0.86, 0.90, 0.98);
        pbr_input.material.base_color = vec4<f32>(
            pbr_input.material.base_color.rgb / max(tex.rgb, vec3<f32>(0.001)) * cooled,
            pbr_input.material.base_color.a,
        );

        var emit = vec3<f32>(0.0);
        if is_wall {
            // 1) 保留并点亮墙面纹理自带的暖色灯光（厂房门灯、医院/商场室内顶灯；tex 为线性空间）。
            let warm_lamp = smoothstep(0.18, 0.48, tex.r)
                * smoothstep(0.10, 0.34, tex.g)
                * smoothstep(0.03, 0.14, tex.r - tex.b);
            emit += vec3<f32>(620.0, 390.0, 145.0) * warm_lamp * night_params.y;

            // 2) 识别偏冷/偏暗的窗格玻璃像素，按建筑世界格 + 窗格 UV 确定性稀疏点亮约 32% 窗户。
            let cool_glass = smoothstep(0.006, 0.045, tex.b - tex.r * 0.92)
                * smoothstep(0.008, 0.04, luma)
                * (1.0 - smoothstep(0.22, 0.46, luma));
            let cell = floor(in.uv * vec2<f32>(4.0, 2.0)) + floor(in.world_position.xz * 0.16);
            let rnd = hash21(cell);
            let lit = smoothstep(0.66, 0.72, rnd);
            // 窗格内侧柔和亮起，避开窗框边缘
            let pane_uv = fract(in.uv * vec2<f32>(4.0, 2.0));
            let pane_mask = smoothstep(0.06, 0.16, pane_uv.x) * smoothstep(0.06, 0.16, 1.0 - pane_uv.x)
                * smoothstep(0.08, 0.18, pane_uv.y) * smoothstep(0.08, 0.18, 1.0 - pane_uv.y);
            let tint = mix(vec3<f32>(560.0, 365.0, 145.0), vec3<f32>(460.0, 390.0, 225.0), fract(rnd * 7.3));
            emit += tint * cool_glass * lit * pane_mask * night_params.y;
        }
        // 给屋顶/墙面一层淡月光天光自发光保底（物理单位，按 ev100=10.7 校准），确保背光面轮廓清晰不死黑。
        let sky_floor = cooled * select(22.0, 32.0, !is_wall) * vec3<f32>(0.84, 0.92, 1.08);
        pbr_input.material.emissive = vec4<f32>(
            pbr_input.material.emissive.rgb + sky_floor + emit,
            1.0,
        );
    }

    var out: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        out.color = apply_pbr_lighting(pbr_input);
    } else {
        out.color = pbr_input.material.base_color;
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
