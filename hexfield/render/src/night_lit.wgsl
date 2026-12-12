#import bevy_pbr::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, fog},
    pbr_functions::apply_fog,
}
#import bevy_core_pipeline::tonemapping::{tone_mapping, screen_space_dither}
#import bevy_render::maths::powsafe

/// 轻量黑夜月光着色器（面向受限核显与限热笔记本）：
/// 直接计算斜射冷银月光 + 低仰角钢蓝轮廓补光 + 金属/水面高光 + 环境光保底 + 距离雾 + ACES，
/// 省去通用 PBR 1500 行集群点光/探针/SSAO/阴影级联分支，黑夜片元开销降低 ~4~6×。
@group(2) @binding(0) var<uniform> base_color: vec4<f32>;
/// rgb = 显示线性空间微弱自发光保底，w = 菲涅尔轮廓提亮系数（单位用，地表为 0）
@group(2) @binding(1) var<uniform> emissive_rim: vec4<f32>;
/// x = 高光强度，y = 高光锐度（Blinn 指数），z = 金属度（影响高光染色），w = 保留
@group(2) @binding(2) var<uniform> spec_params: vec4<f32>;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> @location(0) vec4<f32> {
    var albedo = base_color.rgb;
#ifdef VERTEX_COLORS
    albedo = albedo * in.color.rgb;
#endif

    var n = normalize(in.world_normal);
    if !is_front {
        n = -n;
    }
    let v = normalize(view.world_position.xyz - in.world_position.xyz);

    // 与 world/mod.rs 中黑夜双方向光完全对齐（按主相机 Exposure ev100=10.7 校准后的辐射量）：
    // 1) 主月光：来自 (-130, 155, 110) 的冷银月光
    let l_moon = normalize(vec3<f32>(-130.0, 155.0, 110.0));
    let moon_rad = vec3<f32>(0.315, 0.540, 0.990);
    let ndl_moon = max(dot(n, l_moon), 0.0);

    // 2) 对侧低仰角钢蓝轮廓补光：来自 (155, 85, -135)
    let l_rim = normalize(vec3<f32>(155.0, 85.0, -135.0));
    let rim_rad = vec3<f32>(0.042, 0.100, 0.248);
    let ndl_rim = max(dot(n, l_rim), 0.0);

    // 3) 冷蓝月夜环境光（含轻微半球天光调制，增强坡面/林冠/车体立体感）
    let hemi = 0.68 + 0.32 * clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let ambient = vec3<f32>(0.072, 0.132, 0.305) * hemi;

    let metallic = spec_params.z;
    let diffuse_albedo = albedo * (1.0 - metallic * 0.45);
    var color = diffuse_albedo * (ambient + moon_rad * ndl_moon + rim_rad * ndl_rim);

    // 4) 月光镜面高光（单位金属漆面与夜间水面月光反光）
    let spec_strength = spec_params.x;
    if spec_strength > 0.001 && ndl_moon > 0.0 {
        let h = normalize(l_moon + v);
        let ndh = max(dot(n, h), 0.0);
        let spec = pow(ndh, spec_params.y) * spec_strength * (0.35 + 0.65 * ndl_moon);
        let spec_tint = mix(vec3<f32>(0.68, 0.82, 1.0), albedo * 1.35 + vec3<f32>(0.25), metallic);
        color += spec_tint * spec;
    }

    // 5) 单位掠射冷月轮廓光 + 暗部自发光保底
    let rim_boost = emissive_rim.w;
    if rim_boost > 0.001 {
        let fresnel = pow(1.0 - max(dot(n, v), 0.0), 3.0);
        color += vec3<f32>(0.10, 0.17, 0.30) * fresnel * rim_boost;
    }
    color += emissive_rim.rgb;

    var output_color = vec4<f32>(color, 1.0);
#ifdef DISTANCE_FOG
    output_color = apply_fog(fog, output_color, in.world_position.xyz, view.world_position.xyz);
#endif
#ifdef TONEMAP_IN_SHADER
    output_color = tone_mapping(output_color, view.color_grading);
#ifdef DEBAND_DITHER
    var output_rgb = output_color.rgb;
    output_rgb = powsafe(output_rgb, 1.0 / 2.2);
    output_rgb += screen_space_dither(in.position.xy);
    output_rgb = powsafe(output_rgb, 2.2);
    output_color = vec4<f32>(output_rgb, output_color.a);
#endif
#endif
    return output_color;
}
