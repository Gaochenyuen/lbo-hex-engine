#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::view,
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
    } else if night_params.z > 0.5 {
        // 无阴影快速解析光照路径：跳过 1500 行通用 PBR 集群/探针/阴影循环，
        // 直接按昼/夜双方向光与环境光计算漫反射（roughness 0.84~0.92 建筑视觉几乎无差）。
        let n = normalize(in.world_normal);
        let base_rgb = pbr_input.material.base_color.rgb;
        if night_params.x > 0.5 {
            let l_moon = normalize(vec3<f32>(-130.0, 155.0, 110.0));
            let l_rim = normalize(vec3<f32>(155.0, 85.0, -135.0));
            let ndl_moon = max(dot(n, l_moon), 0.0);
            let ndl_rim = max(dot(n, l_rim), 0.0);
            let hemi = 0.68 + 0.32 * clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
            let light = vec3<f32>(0.072, 0.132, 0.305) * hemi
                + vec3<f32>(0.315, 0.540, 0.990) * ndl_moon
                + vec3<f32>(0.042, 0.100, 0.248) * ndl_rim;
            let emissive_lin = pbr_input.material.emissive.rgb * view.exposure;
            out.color = vec4<f32>(base_rgb * light + emissive_lin, pbr_input.material.base_color.a);
        } else {
            // 白天双方向光（暖阳 + 冷补光 + 天光环境光，与 world/mod.rs 精确对齐）。
            let l_sun = normalize(vec3<f32>(120.0, 200.0, 90.0));
            let l_fill = normalize(vec3<f32>(-150.0, 90.0, -120.0));
            let ndl_sun = max(dot(n, l_sun), 0.0);
            let ndl_fill = max(dot(n, l_fill), 0.0);
            let hemi = 0.82 + 0.18 * clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
            let light = vec3<f32>(0.36, 0.42, 0.49) * hemi
                + vec3<f32>(0.99, 0.86, 0.67) * ndl_sun
                + vec3<f32>(0.04, 0.08, 0.16) * ndl_fill;
            out.color = vec4<f32>(base_rgb * light, pbr_input.material.base_color.a);
        }
    } else {
        out.color = pbr_input.material.base_color;
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
