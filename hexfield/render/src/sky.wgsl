#import bevy_pbr::{
    mesh_view_bindings::{view, globals},
    utils::coords_to_viewport_uv,
}
#import bevy_core_pipeline::tonemapping::{tone_mapping, screen_space_dither}
#import bevy_render::maths::powsafe

@group(2) @binding(0) var<uniform> sky_params: vec4<f32>;
@group(2) @binding(1) var<uniform> sky_celestial_dir: vec4<f32>;
@group(2) @binding(2) var<uniform> sky_zenith_color: vec4<f32>;
@group(2) @binding(3) var<uniform> sky_horizon_color: vec4<f32>;
@group(2) @binding(4) var<uniform> sky_nadir_color: vec4<f32>;

struct SkyVertexOutput {
    @builtin(position) clip_position: vec4<f32>,
};

@vertex
fn vertex(
    @builtin(vertex_index) vertex_index: u32,
    @location(0) _pos: vec3<f32>,
) -> SkyVertexOutput {
    let uv = vec2<f32>(f32(vertex_index & 1u), f32((vertex_index >> 1u) & 1u));
    // 全屏单三角形置于反向 Z 远平面（z = 0.0），配合 depth_compare = GreaterEqual，
    // 被地表/建筑/单位遮挡的像素会被 GPU Early-Z 直接剔除，零无效片元开销。
    let clip_pos = vec4<f32>(uv * vec2<f32>(4.0, -4.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    var out: SkyVertexOutput;
    out.clip_position = clip_pos;
    return out;
}

/// 确定性整数 PCG 哈希：完全避免浮点 `fract` 在不同 GPU 驱动（尤其是 NVIDIA SPIR-V 优化器）下的
/// 精度漂移与晶格折痕，保证 NVIDIA / AMD / Intel / Apple Metal 画面一致顺滑。
fn pcg_u32(v_in: u32) -> u32 {
    let state = v_in * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn hash21_i(p: vec2<i32>) -> f32 {
    let ux = bitcast<u32>(p.x);
    let uy = bitcast<u32>(p.y);
    let h = pcg_u32(ux ^ pcg_u32(uy + 0x9e3779b9u));
    return f32(h & 0x00ffffffu) * (1.0 / 16777216.0);
}

fn hash33_i(p: vec3<i32>) -> vec3<f32> {
    let ux = bitcast<u32>(p.x);
    let uy = bitcast<u32>(p.y);
    let uz = bitcast<u32>(p.z);
    let h0 = pcg_u32(ux ^ pcg_u32(uy ^ pcg_u32(uz)));
    let h1 = pcg_u32(h0 ^ 0x9e3779b9u);
    let h2 = pcg_u32(h1 ^ 0x85ebca6bu);
    let scale = 1.0 / 16777216.0;
    return vec3<f32>(
        f32(h0 & 0x00ffffffu) * scale,
        f32(h1 & 0x00ffffffu) * scale,
        f32(h2 & 0x00ffffffu) * scale,
    );
}

fn value_noise(p: vec2<f32>) -> f32 {
    let fl = floor(p);
    let i = vec2<i32>(fl);
    let f = p - fl;
    // C2 连续五次插值（Perlin quintic），彻底消除大尺度噪声网格折痕与多边形感。
    let u = f * f * f * (f * (f * 6.0 - vec2<f32>(15.0)) + vec2<f32>(10.0));
    let a = hash21_i(i);
    let b = hash21_i(i + vec2<i32>(1, 0));
    let c = hash21_i(i + vec2<i32>(0, 1));
    let d = hash21_i(i + vec2<i32>(1, 1));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm5(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var sum = 0.0;
    var amp = 0.50;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    for (var i = 0; i < 5; i = i + 1) {
        sum += amp * value_noise(p);
        p = rot * p * 2.03 + vec2<f32>(17.3, 9.2);
        amp *= 0.50;
    }
    return sum;
}

fn fbm3(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var sum = 0.0;
    var amp = 0.54;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    for (var i = 0; i < 3; i = i + 1) {
        sum += amp * value_noise(p);
        p = rot * p * 2.05 + vec2<f32>(11.7, 5.1);
        amp *= 0.50;
    }
    return sum;
}

/// 球面星场单层（基于 3D 体素网格，无极点畸变与接缝）。
fn star_layer(dir: vec3<f32>, scale: f32, threshold: f32, bright_min: f32, bright_max: f32, time: f32) -> vec3<f32> {
    let p = dir * scale;
    let fl = floor(p);
    let cell = vec3<i32>(fl);
    let local = (p - fl) - vec3<f32>(0.5);
    let rnd = hash33_i(cell);
    if rnd.x < threshold {
        return vec3<f32>(0.0);
    }
    let offset = (rnd - vec3<f32>(0.5)) * 0.58;
    let d = length(local - offset);
    let size = mix(0.11, 0.21, fract(rnd.y * 13.7));
    let core = 1.0 - smoothstep(0.0, size, d);
    let sparkle = pow(core, 2.4);
    let twinkle = 0.72 + 0.28 * sin(time * (1.2 + rnd.z * 2.8) + rnd.x * 62.83);
    // 冷蓝白 / 纯白 / 淡暖金的自然星色
    let tint = mix(
        vec3<f32>(0.72, 0.86, 1.0),
        vec3<f32>(1.0, 0.93, 0.78),
        fract(rnd.z * 7.3),
    );
    let mag = mix(bright_min, bright_max, pow(fract(rnd.x * 29.1), 1.8));
    return tint * sparkle * twinkle * mag;
}

/// 计算球面云层交点（曲面投影避免地平线处无限拉伸）。
fn cloud_dome_uv(dir: vec3<f32>, altitude: f32) -> vec2<f32> {
    let r = 28.0;
    let dy = max(dir.y, 0.001);
    let t = sqrt(r * r * dy * dy + 2.0 * r * altitude + altitude * altitude) - r * dy;
    return dir.xz * t;
}

@fragment
fn fragment(in: SkyVertexOutput) -> @location(0) vec4<f32> {
    let ndc = coords_to_viewport_uv(in.clip_position.xy, view.viewport)
        * vec2<f32>(2.0, -2.0)
        + vec2<f32>(-1.0, 1.0);
    let view_pos = view.view_from_clip * vec4<f32>(ndc, 1.0, 1.0);
    let view_dir = view_pos.xyz / view_pos.w;
    let dir = normalize((view.world_from_view * vec4<f32>(view_dir, 0.0)).xyz);

    let is_night = sky_params.x > 0.5;
    let cloud_cover = sky_params.y;
    let star_strength = sky_params.z;
    let t = globals.time * sky_params.w;

    let cel_dir = normalize(sky_celestial_dir.xyz);
    let disc_radius = sky_celestial_dir.w;
    let cos_theta = dot(dir, cel_dir);
    let cel_pos = max(cos_theta, 0.0);

    // ---- 1. 天空大气渐变（天顶蔚蓝/深靛 → 中空晴蓝/夜蓝 → 地平线薄雾 → 地平以下衔接） ----
    var color: vec3<f32>;
    let up = clamp(dir.y, 0.0, 1.0);
    // 收紧地平雾带，确保低仰角视角（5°~22°）依然呈现清澈蔚蓝天空与鲜明白云对比。
    let horizon_band = pow(1.0 - up, 8.2);
    let mid_band = pow(1.0 - up, 2.2);

    if dir.y >= 0.0 {
        let mid_col = mix(sky_zenith_color.rgb, sky_horizon_color.rgb, 0.34);
        color = mix(sky_zenith_color.rgb, mid_col, mid_band);
        color = mix(color, sky_horizon_color.rgb, horizon_band);
    } else {
        let down = clamp(-dir.y, 0.0, 1.0);
        let below_t = smoothstep(0.0, 0.24, down);
        let deep_t = smoothstep(0.24, 0.78, down);
        color = mix(sky_horizon_color.rgb, sky_nadir_color.rgb, below_t);
        color = mix(color, sky_nadir_color.rgb * 0.56, deep_t);
    }

    // ---- 2. 大气米氏散射光晕（白天暖金阳光晕 / 黑夜银蓝月晕） ----
    if !is_night {
        let mie_wide = pow(cel_pos, 3.2) * 0.14;
        let mie_tight = pow(cel_pos, 14.0) * (0.38 + 0.38 * horizon_band);
        let mie_corona = pow(cel_pos, 150.0) * 1.85;
        let horizon_mask = smoothstep(-0.06, 0.04, dir.y);
        color += vec3<f32>(1.0, 0.82, 0.50) * mie_wide * horizon_mask;
        color += vec3<f32>(1.15, 0.86, 0.46) * mie_tight * horizon_mask;
        color += vec3<f32>(1.25, 1.05, 0.72) * mie_corona * smoothstep(-0.02, 0.02, dir.y);
    } else {
        let moon_wide = pow(cel_pos, 2.8) * 0.018;
        let moon_mid = pow(cel_pos, 12.0) * (0.048 + 0.045 * horizon_band);
        let moon_corona = pow(cel_pos, 145.0) * 0.28;
        let horizon_mask = smoothstep(-0.06, 0.04, dir.y);
        color += vec3<f32>(0.45, 0.66, 1.0) * moon_wide * horizon_mask;
        color += vec3<f32>(0.58, 0.78, 1.0) * moon_mid * horizon_mask;
        color += vec3<f32>(0.76, 0.88, 1.0) * moon_corona * smoothstep(-0.02, 0.02, dir.y);
    }

    // ---- 3. 太阳 / 月亮本体 + 夜空繁星 ----
    var celestial_emit = vec3<f32>(0.0);
    var stars = vec3<f32>(0.0);
    if dir.y > -0.02 {
        let theta = acos(clamp(cos_theta, -1.0, 1.0));
        if !is_night {
            let disc = 1.0 - smoothstep(disc_radius * 0.70, disc_radius * 1.12, theta);
            celestial_emit = vec3<f32>(7.5, 6.2, 4.2) * disc;
        } else {
            // 夜间繁星（主亮星 + 细密背景星两层）
            if dir.y > 0.01 && star_strength > 0.01 {
                let star_fade = smoothstep(0.012, 0.11, dir.y)
                    * (1.0 - 0.85 * pow(cel_pos, 14.0));
                let s1 = star_layer(dir, 82.0, 0.885, 0.85, 3.2, t);
                let s2 = star_layer(dir, 152.0, 0.875, 0.32, 1.35, t * 0.85 + 11.0);
                stars = (s1 + s2) * star_fade * star_strength;
            }
            // 月亮本体：带月海明暗纹理、微盈凸月明暗交界与临边昏暗
            if theta < disc_radius * 1.35 {
                let up_ref = vec3<f32>(0.0, 1.0, 0.0);
                let moon_right = normalize(cross(up_ref, cel_dir));
                let moon_up = cross(cel_dir, moon_right);
                let local_xy = vec2<f32>(dot(dir, moon_right), dot(dir, moon_up)) / disc_radius;
                let r2 = dot(local_xy, local_xy);
                let disc = 1.0 - smoothstep(0.92, 1.04, sqrt(r2));
                if disc > 0.001 {
                    let nz = sqrt(max(1.0 - r2, 0.0));
                    let maria_n = fbm3(local_xy * 2.15 + vec2<f32>(2.4, -1.3));
                    let maria = mix(0.60, 1.05, smoothstep(0.32, 0.68, maria_n));
                    let limb = 0.78 + 0.22 * nz;
                    let phase_lit = smoothstep(-0.82, -0.35, local_xy.x * 0.78 + nz * 0.58);
                    let moon_surface = maria * limb * mix(0.18, 1.0, phase_lit);
                    celestial_emit = vec3<f32>(1.60, 1.72, 1.96) * moon_surface * disc;
                }
            }
        }
    }

    // ---- 4. 曲面双层程序化云层（蓬松立体积云 + 高空丝状卷云） ----
    var cloud_alpha = 0.0;
    var cloud_color = vec3<f32>(0.0);
    if dir.y > 0.004 && cloud_cover > 0.01 {
        let h_fade = smoothstep(0.006, 0.085, dir.y);

        // 4a. 高空轻盈卷云（风向拉伸）
        let uv_high = cloud_dome_uv(dir, 5.2) * vec2<f32>(0.24, 0.56)
            + vec2<f32>(t * 0.022, -t * 0.011);
        let warp_h = fbm3(uv_high * 0.75 + vec2<f32>(4.1, 2.7)) * 0.55;
        let cirrus_raw = fbm3(uv_high + vec2<f32>(warp_h, -warp_h * 0.6));
        let cirrus_d = smoothstep(0.55, 0.80, cirrus_raw) * 0.42 * cloud_cover * h_fade;

        // 4b. 低层蓬松立体积云（较高频率 + 域扭曲 + 方向性受光/云底阴影 + 银边散射）
        let uv_low = cloud_dome_uv(dir, 2.6) * 0.44
            + vec2<f32>(2.8 + t * 0.042, 1.6 + t * 0.018);
        let warp_l = vec2<f32>(
            fbm3(uv_low * 0.65 + vec2<f32>(1.7, 9.2)),
            fbm3(uv_low * 0.65 + vec2<f32>(8.3, 2.8)),
        );
        let p_low = uv_low + (warp_l - vec2<f32>(0.5)) * 0.92;
        let cumulus_raw = fbm5(p_low);
        // 叠加一阶蓬松团簇包络，使云朵呈自然分团的棉絮状而非均匀薄雾
        let cluster = fbm3(p_low * 0.42 + vec2<f32>(-3.2, 6.4));
        let cumulus_shape = cumulus_raw * 0.72 + cluster * 0.34;
        let thr_lo = mix(0.60, 0.48, clamp(cloud_cover, 0.0, 1.2));
        let cumulus_d = smoothstep(thr_lo, thr_lo + 0.22, cumulus_shape) * h_fade;

        // 沿天体方向偏移采样，塑造鲜明的明亮云顶与柔和蓝灰云底
        let light_step = normalize(cel_dir.xz + vec2<f32>(1e-4, 0.0)) * 0.28;
        let lit_sample = fbm3(p_low + light_step);
        let sun_facing = clamp((cumulus_raw - lit_sample) * 3.4 + 0.54, 0.0, 1.0);
        let silver_lining = pow(cel_pos, 8.0) * (1.0 - cumulus_d * 0.50);

        if !is_night {
            let top_col = vec3<f32>(1.65, 1.60, 1.52);
            let base_col = vec3<f32>(0.34, 0.46, 0.66);
            var cum_col = mix(base_col, top_col, sun_facing);
            cum_col += vec3<f32>(0.95, 0.72, 0.38) * silver_lining;
            cum_col = mix(sky_horizon_color.rgb, cum_col, smoothstep(0.008, 0.12, dir.y));

            let cir_col = mix(vec3<f32>(1.05, 1.12, 1.22), vec3<f32>(1.35, 1.24, 1.05), pow(cel_pos, 4.0));
            let total_a = clamp(cirrus_d + cumulus_d * (1.0 - cirrus_d * 0.40), 0.0, 0.96);
            cloud_alpha = total_a;
            cloud_color = mix(cir_col, cum_col, clamp(cumulus_d / max(total_a, 0.001), 0.0, 1.0));
        } else {
            let dark_body = vec3<f32>(0.010, 0.019, 0.040);
            let moon_rim = vec3<f32>(0.068, 0.112, 0.195);
            var cum_col = mix(dark_body, moon_rim, sun_facing * 0.78 + 0.10);
            // 云遮月/月透云的冷银亮边
            cum_col += vec3<f32>(0.34, 0.48, 0.72) * silver_lining;
            cum_col = mix(sky_horizon_color.rgb, cum_col, smoothstep(0.008, 0.12, dir.y));

            let cir_col = vec3<f32>(0.055, 0.090, 0.160) + vec3<f32>(0.18, 0.28, 0.46) * pow(cel_pos, 5.0);
            let total_a = clamp(cirrus_d * 0.78 + cumulus_d * 0.85 * (1.0 - cirrus_d * 0.35), 0.0, 0.88);
            cloud_alpha = total_a;
            cloud_color = mix(cir_col, cum_col, clamp(cumulus_d * 0.85 / max(total_a, 0.001), 0.0, 1.0));
        }
    }

    // ---- 5. 合成：天空底色 + 星辰（被云遮挡）+ 太阳/月亮（薄云透光）+ 云层 ----
    color += stars * (1.0 - cloud_alpha * 0.96);
    let cel_occlude = select(0.55, 0.72, is_night);
    color = mix(color, cloud_color, cloud_alpha);
    color += celestial_emit * (1.0 - cloud_alpha * cel_occlude);

    var output_color = vec4<f32>(color, 1.0);
#ifdef TONEMAP_IN_SHADER
    output_color = tone_mapping(output_color, view.color_grading);
#ifdef DEBAND_DITHER
    var output_rgb = output_color.rgb;
    output_rgb = powsafe(output_rgb, 1.0 / 2.2);
    output_rgb += screen_space_dither(in.clip_position.xy);
    output_rgb = powsafe(output_rgb, 2.2);
    output_color = vec4<f32>(output_rgb, output_color.a);
#endif
#endif
    return output_color;
}
