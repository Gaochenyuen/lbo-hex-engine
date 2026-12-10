//! 确定性随机数：ChaCha12 包装器。
//!
//! 与旧参考实现使用同一算法与版本（rand 0.8 / rand_chacha 0.3，serde1），
//! 所有抽样直接委托给 rand 的 `Rng`/`SliceRandom`，保证同种子同调用序列
//! 产生**逐位相同**的随机流；serde 表示与 `ChaCha12Rng` 完全兼容，
//! 旧存档可直接反序列化为本类型并继续抽样。

use rand::distributions::{Distribution, Standard};
use rand::seq::SliceRandom;
use rand::{Rng as _, RngCore, SeedableRng};
use rand_chacha::ChaCha12Rng;

/// ChaCha12 随机数生成器（可序列化，流与 `ChaCha12Rng` 逐位一致）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Rng(ChaCha12Rng);

impl Rng {
    /// 与 `ChaCha12Rng::seed_from_u64` 完全一致的种子展开。
    pub fn seed_from_u64(seed: u64) -> Self {
        Rng(ChaCha12Rng::seed_from_u64(seed))
    }

    /// 包装一个已有的 `ChaCha12Rng`（例如从旧存档反序列化得到的）。
    pub fn from_inner(inner: ChaCha12Rng) -> Self {
        Rng(inner)
    }

    pub fn inner(&self) -> &ChaCha12Rng {
        &self.0
    }

    pub fn inner_mut(&mut self) -> &mut ChaCha12Rng {
        &mut self.0
    }

    pub fn into_inner(self) -> ChaCha12Rng {
        self.0
    }

    /// 区间抽样：**必须**委托 rand 0.8 的 `Rng::gen_range`，保证流一致。
    pub fn gen_range<T, R>(&mut self, range: R) -> T
    where
        T: rand::distributions::uniform::SampleUniform,
        R: rand::distributions::uniform::SampleRange<T>,
    {
        self.0.gen_range(range)
    }

    /// 标准分布抽样（bool / f32 / f64 / u64 / i32 …）。
    pub fn gen<T>(&mut self) -> T
    where
        Standard: Distribution<T>,
    {
        self.0.gen()
    }

    /// 原地洗牌（委托 rand 0.8 `SliceRandom::shuffle`，流一致）。
    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        slice.shuffle(&mut self.0);
    }
}

impl RngCore for Rng {
    fn next_u32(&mut self) -> u32 {
        self.0.next_u32()
    }

    fn next_u64(&mut self) -> u64 {
        self.0.next_u64()
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.fill_bytes(dest)
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand::Error> {
        self.0.try_fill_bytes(dest)
    }
}

impl SeedableRng for Rng {
    type Seed = <ChaCha12Rng as SeedableRng>::Seed;

    fn from_seed(seed: Self::Seed) -> Self {
        Rng(ChaCha12Rng::from_seed(seed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::Rng as _;

    #[test]
    fn same_seed_same_stream() {
        let mut a = Rng::seed_from_u64(42);
        let mut b = Rng::seed_from_u64(42);
        for _ in 0..100 {
            assert_eq!(a.gen_range(0..100), b.gen_range(0..100));
            assert_eq!(a.gen::<f64>().to_bits(), b.gen::<f64>().to_bits());
            assert_eq!(a.gen::<bool>(), b.gen::<bool>());
        }
    }

    #[test]
    fn serde_round_trip_continues_stream() {
        let mut a = Rng::seed_from_u64(7);
        for _ in 0..10 {
            a.gen_range(0..1000);
        }
        let json = serde_json::to_string(&a).unwrap();
        let mut b: Rng = serde_json::from_str(&json).unwrap();
        for _ in 0..100 {
            assert_eq!(a.gen_range(0..100), b.gen_range(0..100));
        }
    }

    /// serde 表示必须与裸 ChaCha12Rng 完全兼容（旧存档可直接读入）。
    #[test]
    fn serde_compatible_with_chacha12() {
        let raw = ChaCha12Rng::seed_from_u64(99);
        let json = serde_json::to_string(&raw).unwrap();
        let mut wrapped: Rng = serde_json::from_str(&json).unwrap();
        let mut raw2 = raw.clone();
        for _ in 0..50 {
            assert_eq!(wrapped.gen_range(0..100), raw2.gen_range(0..100));
        }
        let json2 = serde_json::to_string(&wrapped).unwrap();
        let _: ChaCha12Rng = serde_json::from_str(&json2).unwrap();
    }

    #[test]
    fn shuffle_deterministic() {
        let mut a = Rng::seed_from_u64(5);
        let mut b = Rng::seed_from_u64(5);
        let mut va: Vec<i32> = (0..20).collect();
        let mut vb: Vec<i32> = (0..20).collect();
        a.shuffle(&mut va);
        b.shuffle(&mut vb);
        assert_eq!(va, vb);
    }
}