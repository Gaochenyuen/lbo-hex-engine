//! 通用六角世界视图协议（WorldView）。
//!
//! 引擎只消费本协议，不知道任何具体游戏规则。协议字段与旧版
//! `GameSnapshot` 的视觉子集一一对应（JSON 形状尽量一致：Hex 键为 "q,r"），
//! 但语义全部通用化：
//! - `Team` → `side: u8` + 视图调色板 `sides`；
//! - `UnitKind` → `model: String`（模型键）+ 视觉布尔标志；
//! - 会话播放状态 → 游戏侧按播放步发出 successive WorldView + 特效事件。

use std::collections::{BTreeMap, BTreeSet};

/// Luau 空表无法区分数组/对象：空 map 与 null 一律接受为空序列。
/// 直接使用 serde Visitor 流式解码，避免先构造整棵 `serde_json::Value` 树带来的大量堆分配。
pub fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    struct LenientVecVisitor<T>(std::marker::PhantomData<T>);

    impl<'de, T: serde::Deserialize<'de>> serde::de::Visitor<'de> for LenientVecVisitor<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a sequence, empty map, or null")
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D2: serde::Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(item) = seq.next_element()? {
                out.push(item);
            }
            Ok(out)
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            if map.next_key::<serde::de::IgnoredAny>()?.is_none() {
                Ok(Vec::new())
            } else {
                Err(serde::de::Error::custom("expected sequence or empty map"))
            }
        }
    }

    d.deserialize_any(LenientVecVisitor(std::marker::PhantomData))
}

/// 同 lenient_vec，用于 BTreeSet 字段（流式直插 BTreeSet，零中间 Vec / Value 分配）。
pub fn lenient_set<'de, D, T>(d: D) -> Result<BTreeSet<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Ord,
{
    struct LenientSetVisitor<T>(std::marker::PhantomData<T>);

    impl<'de, T: serde::Deserialize<'de> + Ord> serde::de::Visitor<'de> for LenientSetVisitor<T> {
        type Value = BTreeSet<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a sequence, empty map, or null")
        }

        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(BTreeSet::new())
        }

        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(BTreeSet::new())
        }

        fn visit_some<D2: serde::Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_any(self)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeSet::new();
            while let Some(item) = seq.next_element()? {
                out.insert(item);
            }
            Ok(out)
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            if map.next_key::<serde::de::IgnoredAny>()?.is_none() {
                Ok(BTreeSet::new())
            } else {
                Err(serde::de::Error::custom("expected sequence or empty map"))
            }
        }
    }

    d.deserialize_any(LenientSetVisitor(std::marker::PhantomData))
}


pub use hexfield_ops::hex::Hex;

/// 地图海拔取值范围（含）。纯呈现协议常量，与旧版地图编辑器一致。
pub const ELEV_MIN: i32 = -2;
pub const ELEV_MAX: i32 = 5;

/// 一方阵营的呈现描述。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SideStyle {
    /// 主色（线性空间 RGB 由引擎转换；此处给 sRGB 0-255）。
    pub color: [u8; 3],
    /// 深色（徽章/描边/旗帜）。
    pub dark: [u8; 3],
    /// 显示名（UI 用）。
    pub name: String,
}

impl SideStyle {
    /// 默认双阵营调色板：与旧渲染器完全一致
    /// （兵牌/据点 #5aa2dc / #d46755，旗帜深色 58,132,206 / 206,78,62）。
    pub fn default_palette() -> Vec<SideStyle> {
        vec![
            SideStyle {
                color: [90, 162, 220],
                dark: [58, 132, 206],
                name: "Blue".into(),
            },
            SideStyle {
                color: [212, 103, 85],
                dark: [206, 78, 62],
                name: "Red".into(),
            },
        ]
    }
}

/// 地形网格视图。字段语义与旧版 GameMap 相同。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct MapView {
    pub cols: i32,
    pub rows: i32,
    /// 0 = 白天，1 = 夜晚。
    #[serde(default)]
    pub night: bool,
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub obstacles: BTreeSet<Hex>,
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub forests: BTreeSet<Hex>,
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub buildings: BTreeSet<Hex>,
    /// 建筑外观键（字符串，引擎模型包按键注册；缺省 "default"）。
    #[serde(default)]
    pub building_types: BTreeMap<Hex, String>,
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub water: BTreeSet<Hex>,
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub roads: BTreeSet<Hex>,
    /// 只保存非零海拔。
    #[serde(default)]
    pub elevations: BTreeMap<Hex, i32>,
    /// 内容包自定义地块：每格至多一种类型，键来自 `assets/terrain.json`。
    /// 与内置地形集合可同时存在；规则由内容包按类型的 `base` 展开。
    #[serde(default)]
    pub terrain: BTreeMap<Hex, String>,
}

impl MapView {
    pub fn elevation_at(&self, h: Hex) -> i32 {
        self.elevations.get(&h).copied().unwrap_or(0)
    }
    pub fn contains(&self, h: Hex) -> bool {
        let (col, row) = hexfield_ops::hex::offset_from_axial(h);
        col >= 0 && col < self.cols && row >= 0 && row < self.rows
    }
}

/// 单位视图。`model` 是引擎模型包中的字符串键；游戏内容负责
/// 单位类型 → 模型键映射。视觉标志由游戏解析（引擎不再认识兵种）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UnitView {
    /// 模型键（旧版 kind.behavior().base() 的名字，如 "Tank"）。
    pub model: String,
    /// 变体名（徽章/标识用，可空）。
    #[serde(default)]
    pub variant: String,
    pub side: u8,
    /// 装备体系索引（模型包用它选美制/苏俄制外观；通用化为 u8）。
    #[serde(default)]
    pub faction: u8,
    pub pos: Hex,
    /// 显示标签（"A"/"1"…）。
    pub label: String,
    pub hp: i32,
    pub max_hp: i32,
    #[serde(default)]
    pub actions_left: i32,
    /// 步兵（徒步步兵模型/徽章）。
    #[serde(default)]
    pub foot: bool,
    /// 空中单位。
    #[serde(default)]
    pub air: bool,
    /// 架设/展开状态（火炮等）。
    #[serde(default)]
    pub deployed: bool,
    /// 屋顶状态（影响视觉高度）。
    #[serde(default)]
    pub rooftop: bool,
    #[serde(default)]
    pub suppressed: bool,
    #[serde(default)]
    pub display_suppression: i32,
    #[serde(default)]
    pub missile_mode: bool,
    #[serde(default)]
    pub aa_mode: bool,
    /// 对当前观察方是否可见（游戏侧解析；迷雾外单位由游戏决定是否下发）。
    #[serde(default = "default_true")]
    pub visible: bool,
    /// 搭载单位。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub passengers: Vec<UnitView>,
    /// 视觉高度偏移（格海拔之外的附加，如飞行高度；引擎默认按 air/rooftop 计算）。
    #[serde(default)]
    pub height: f32,
    /// 空中悬浮高度（米，格地表之上）。0 = 引擎默认 7.0；
    /// 旧版各机型 7.7/8.4/9.2/9.8 由游戏侧按模型键下发。
    #[serde(default)]
    pub hover: f32,
    /// 步兵班支援武器外观键（"gpmg" | "under" | 空）。
    /// 通用视觉标志：决定班组第三名士兵的武器姿态。
    #[serde(default)]
    pub squad_weapon: String,
}

fn default_true() -> bool {
    true
}

/// 关键据点视图。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct KeypointView {
    pub hex: Hex,
    /// "hq" | "keypoint"（模型包按键注册外观）。
    pub kind: String,
    /// 控制方 side；None = 中立。
    pub owner: Option<u8>,
    /// 标签（UI 用）。
    #[serde(default)]
    pub label: String,
}

/// 迷雾视图（对当前观察方）。语义与旧版 VisionResult 相同。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct FogView {
    /// 己方地形可见格。
    #[serde(default, deserialize_with = "crate::view::lenient_set")]
    pub terrain: BTreeSet<Hex>,
    /// 可见敌军格。
    #[serde(default, deserialize_with = "crate::view::lenient_set")]
    pub enemy_units: BTreeSet<Hex>,
    /// 每格到最近己方单位的 BFS 路程与视野值。
    pub dist: BTreeMap<Hex, (i32, i32)>,
    /// 全图可见（试验模式/回放）。
    #[serde(default)]
    pub reveal_all: bool,
}

/// 幽灵标记（最后已知敌方位置）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct GhostView {
    pub hex: Hex,
    pub model: String,
    pub side: u8,
    pub turn: i32,
}

/// 被击毁单位的视觉描述（残骸生成用；游戏侧在弹着事件里下发）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct KilledView {
    pub hex: Hex,
    pub model: String,
    pub side: u8,
    #[serde(default)]
    pub faction: u8,
    #[serde(default)]
    pub air: bool,
    #[serde(default)]
    pub foot: bool,
    #[serde(default)]
    pub label: String,
}

/// 防空武器对攻击机的一次射击（视觉结果由游戏判定后下发）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct AaShotView {
    pub shooter: Hex,
    #[serde(default)]
    pub hit: bool,
    #[serde(default)]
    pub damaged: bool,
}

/// 特效事件（游戏 → 引擎，按发生顺序）。键与旧版 UiEvent/VisualEvent
/// 的视觉语义对应；全部参数通用命名，游戏规则不下沉到引擎。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind")]
pub enum EffectEvent {
    /// 开火（曳光/弹道/爆炸/烟幕/残骸）。
    Fire {
        from: Hex,
        to: Hex,
        #[serde(default)]
        miss: bool,
        /// 攻击方 side/标签（用于朝向与步兵开火姿态）。
        #[serde(default)]
        side: u8,
        #[serde(default)]
        label: String,
        /// 范围攻击（抛物线 + 多格爆炸）。
        #[serde(default)]
        area: bool,
        /// 烟幕弹（落点烟云，无伤害演出）。
        #[serde(default)]
        smoke_shell: bool,
        /// 副武器/导弹模式（直射弹道）。
        #[serde(default)]
        missile: bool,
        /// 防空导弹模式。
        #[serde(default)]
        aa: bool,
        /// 是否击毁（镜头震动）。
        #[serde(default)]
        killed: bool,
        /// 范围爆炸格集合。
        #[serde(deserialize_with = "crate::view::lenient_vec", default)]
        blast: Vec<Hex>,
        /// 本次击毁的单位（残骸 + 浓烟）。
        #[serde(deserialize_with = "crate::view::lenient_vec", default)]
        killed_units: Vec<KilledView>,
        /// 演出延迟（秒）。
        #[serde(default)]
        delay: f32,
    },
    /// 爆炸/击毁。
    Blast { hex: Hex, #[serde(default)] big: bool },
    /// 移动（引擎据此做路径动画；缺省用位置差分）。
    Move {
        label: String,
        side: u8,
        #[serde(default, deserialize_with = "crate::view::lenient_vec")]
        path: Vec<Hex>,
        #[serde(default)]
        air: bool,
        #[serde(default)]
        delay: f32,
    },
    /// 烟雾弹落点。
    Smoke { hex: Hex },
    /// 支援打击演出。
    Strike {
        /// 落点中心。
        hex: Hex,
        /// 游戏侧支援类型键（不透明，仅日志用）。
        #[serde(default, rename = "strike_kind")]
        kind: String,
        /// 演出样式："barrage"（炮兵齐射）| "smoke"（烟幕）|
        /// "strafe"（机炮扫射）| "bomb"（制导炸弹）。缺省 "barrage"。
        #[serde(default)]
        style: String,
        #[serde(default)]
        side: u8,
        /// 火力覆盖区（齐射每格一发）。
        #[serde(deserialize_with = "crate::view::lenient_vec", default)]
        blast: Vec<Hex>,
        /// 空中支援实际开火格（按打击顺序）。
        #[serde(deserialize_with = "crate::view::lenient_vec", default)]
        targets: Vec<Hex>,
        #[serde(deserialize_with = "crate::view::lenient_vec", default)]
        killed_units: Vec<KilledView>,
        /// 防空拦截射击（按顺序）。
        #[serde(deserialize_with = "crate::view::lenient_vec", default)]
        aa_shots: Vec<AaShotView>,
        /// 攻击机被击落（未实施对地攻击）。
        #[serde(default)]
        aircraft_lost: bool,
        #[serde(default)]
        delay: f32,
    },
    /// 自定义（模型包/游戏扩展）。
    Custom { name: String, #[serde(default)] payload: serde_json::Value },
}

/// 已呼叫、尚未抵达的支援落点标记（游戏侧计算覆盖区后下发）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SupportMarkerView {
    /// 支援类型键（不透明）。
    #[serde(default)]
    pub kind: String,
    /// 落点中心。
    pub hex: Hex,
    /// 呼叫方 side（引擎只显示当前观察方自己的标记）。
    pub side: u8,
    /// 覆盖区/搜索区格集合。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub area: Vec<Hex>,
}

/// 当前选中单位的持久标识（移动后仍能跟踪）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SelectedView {
    pub side: u8,
    pub label: String,
    #[serde(default)]
    pub air: bool,
    pub pos: Hex,
}

/// 需要在屏幕上高亮兵牌的单位引用（通用引导，如教程“点击兵牌”）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct GuideMarkerView {
    pub side: u8,
    pub label: String,
}

/// 交互/选择视图（游戏 → 引擎的高亮与相机指令）。
///
/// 字段与旧版 `BattleInteraction` 的视觉子集一一对应；所有集合都由
/// 游戏侧规则计算后下发，引擎只负责画。模式用字符串键（"normal" /
/// "artillery" / "load" / "unload" / 游戏自定义），引擎不认识具体规则。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct InteractionView {
    /// 当前观察方。
    #[serde(default)]
    pub viewer_side: u8,
    /// 悬停格（引擎输入也会写回本地副本，见 input 模块）。
    #[serde(default)]
    pub hover: Option<Hex>,
    /// 选中单位。
    #[serde(default)]
    pub selected: Option<SelectedView>,
    /// 招募/部署面板打开时禁用兵牌选中与兵牌手形光标。
    #[serde(default)]
    pub unit_pick_disabled: bool,
    /// 交互模式键（"normal" / "artillery" / "load" / "unload" / …）。
    #[serde(default)]
    pub mode: String,
    /// 可达域高亮。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub reachable: BTreeSet<Hex>,
    /// 攻击目标高亮。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub attackable: BTreeSet<Hex>,
    /// 被阻挡格（不可进入的相邻格提示）。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub blocked: BTreeSet<Hex>,
    /// 间瞄炮击目标格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub artillery_targets: BTreeSet<Hex>,
    /// 装载目标格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub load_targets: BTreeSet<Hex>,
    /// 卸载落点格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub unload_targets: BTreeSet<Hex>,
    /// 补给目标格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub supply_targets: BTreeSet<Hex>,
    /// 支援瞄准模式键（None = 未瞄准）。
    #[serde(default)]
    pub support_aim: Option<String>,
    /// 支援目标选择：可呼叫格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub support_targets: BTreeSet<Hex>,
    /// 支援火力覆盖预览格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub support_blast: BTreeSet<Hex>,
    /// 支援落点附近的敌方防空威胁格。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub support_aa: BTreeSet<Hex>,
    /// 所选单位视野视图：格 → 视野_band 级别（1/2/4，通用化为 u8）。
    #[serde(default)]
    pub unit_sight: Option<BTreeMap<Hex, u8>>,
    /// 路径预览。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub path_preview: Vec<Hex>,
    /// 烟幕弹待发射状态。
    #[serde(default)]
    pub smoke_pending: bool,
    /// 同时攻击模式。
    #[serde(default)]
    pub simul_mode: bool,
    /// 补给模式。
    #[serde(default)]
    pub supply_mode: bool,
    /// 测距/LOS 检查器模式。
    #[serde(default)]
    pub ranger_mode: bool,
    /// 测距起点/终点。
    #[serde(default)]
    pub ranger_first: Option<Hex>,
    #[serde(default)]
    pub ranger_last: Option<Hex>,
    /// 部署区域高亮（非空时开局镜头聚焦该区）。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub deploy_cells: BTreeSet<Hex>,
    /// 通用引导/目标高亮格（教程指引、任务标点等；醒目金框提示）。
    #[serde(deserialize_with = "crate::view::lenient_set", default)]
    pub guide_cells: BTreeSet<Hex>,
    /// 需要高亮兵牌的单位（教程“点击兵牌选中”等；不铺格高亮）。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub guide_markers: Vec<GuideMarkerView>,
    /// 相机目标（世界坐标由引擎换算）。
    #[serde(default)]
    pub camera_focus: Option<Hex>,
}

impl InteractionView {
    pub fn selected_pos(&self) -> Option<Hex> {
        self.selected.as_ref().map(|s| s.pos)
    }
}

/// 菜单地图预览的部署区染色（主菜单 build_preview：蓝/红出发区）。
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct PreviewZone {
    pub side: u8,
    #[serde(default)]
    pub cells: Vec<Hex>,
}

/// 一帧完整世界视图。宿主仅在 revision 变化时向脚本索取。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WorldView {
    pub revision: u64,
    /// 场景重建版本（换图/读档时 +1，引擎整体重建）。
    pub scene_revision: u64,
    pub map: MapView,
    #[serde(default, deserialize_with = "crate::view::lenient_vec")]
    pub sides: Vec<SideStyle>,
    /// 地面单位（键 = Hex，与旧版 JSON 一致）。
    pub units: BTreeMap<Hex, UnitView>,
    #[serde(default)]
    pub air_units: BTreeMap<Hex, UnitView>,
    #[serde(default)]
    pub smoke: BTreeMap<Hex, i32>,
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub keypoints: Vec<KeypointView>,
    #[serde(default)]
    pub fog: FogView,
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub ghosts: Vec<GhostView>,
    /// 迷雾开火警告标记。
    #[serde(default)]
    pub fog_fire_marks: BTreeMap<Hex, i32>,
    #[serde(default)]
    pub interaction: InteractionView,
    /// 已呼叫、尚未抵达的支援落点标记。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub support_markers: Vec<SupportMarkerView>,
    /// 本视图附带的特效事件（引擎消费后清空）。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub effects: Vec<EffectEvent>,
    /// 试验模式：迷雾外单位暗色显示。
    #[serde(default)]
    pub test_mode: bool,
    /// 菜单地图预览的双方部署区（仅 minimap 预览用）。
    #[serde(default)]
    pub preview_zones: Vec<PreviewZone>,
}