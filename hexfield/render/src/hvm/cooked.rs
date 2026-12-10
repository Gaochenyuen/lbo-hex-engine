//! Optional build-time cache of the four reduced meshes. The source remains authoritative.
use super::{reduced, source_meshes, RawMesh};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

// Bump this key when changing the vertex layout or reduction algorithm.
pub(super) fn path(dir: &Path, source: &[u8]) -> PathBuf {
    let endian = if cfg!(target_endian = "little") {
        "le"
    } else {
        "be"
    };
    dir.join(format!(
        "lod1-{endian}-{}.bin",
        blake3::hash(source).to_hex()
    ))
}

fn take<'a>(input: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (part, rest) = input.split_at_checked(count)?;
    *input = rest;
    Some(part)
}

fn array<T: bytemuck::Pod>(input: &mut &[u8], count: usize) -> Option<Vec<T>> {
    let bytes = take(input, count.checked_mul(std::mem::size_of::<T>())?)?;
    let mut result = vec![T::zeroed(); count];
    bytemuck::cast_slice_mut(&mut result).copy_from_slice(bytes);
    Some(result)
}

pub(super) fn load(path: &Path) -> Option<[RawMesh; 4]> {
    let data = std::fs::read(path).ok()?;
    let (digest, mut input) = data.split_at_checked(32)?;
    if blake3::hash(input).as_bytes() != digest {
        return None;
    }
    let mut parts = Vec::with_capacity(4);
    for _ in 0..4 {
        let vertices = u32::from_le_bytes(take(&mut input, 4)?.try_into().ok()?) as usize;
        let count = u32::from_le_bytes(take(&mut input, 4)?.try_into().ok()?) as usize;
        let mesh = RawMesh {
            positions: array(&mut input, vertices)?,
            normals: array(&mut input, vertices)?,
            colors: array(&mut input, vertices)?,
            indices: array(&mut input, count)?,
        };
        if mesh.indices.iter().any(|&i| i as usize >= vertices) {
            return None;
        }
        parts.push(mesh);
    }
    if !input.is_empty() {
        return None;
    }
    parts.try_into().ok()
}

pub fn prepare(source: &Path, dir: &Path) -> Result<(), String> {
    let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
    let output = path(dir, &bytes);
    if load(&output).is_some() {
        return Ok(());
    }
    let (_, _, body, turret) = source_meshes(&bytes)?;
    let mut payload = Vec::<u8>::new();
    for mesh in reduced(&body, &turret) {
        payload.extend_from_slice(&(mesh.positions.len() as u32).to_le_bytes());
        payload.extend_from_slice(&(mesh.indices.len() as u32).to_le_bytes());
        payload.extend_from_slice(bytemuck::cast_slice(&mesh.positions));
        payload.extend_from_slice(bytemuck::cast_slice(&mesh.normals));
        payload.extend_from_slice(bytemuck::cast_slice(&mesh.colors));
        payload.extend_from_slice(bytemuck::cast_slice(&mesh.indices));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.write_all(blake3::hash(&payload).as_bytes())
        .and_then(|_| file.write_all(&payload))
        .map_err(|e| e.to_string())?;
    file.persist(&output).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_matches_source_and_recovers_after_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("triangle.hvm");
        let mut bytes = b"HVM1".to_vec();
        bytes.extend_from_slice(&2u32.to_le_bytes());
        for n in [1.0f32, 0., 0., 0.] {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
        for count in [3u32, 3] {
            bytes.extend_from_slice(&count.to_le_bytes());
        }
        for xyz in [[0i16, 0, 0], [1, 0, 0], [0, 1, 0]] {
            for n in xyz {
                bytes.extend_from_slice(&n.to_le_bytes());
            }
            bytes.extend_from_slice(&[0, 0, 127, 100, 140, 180]);
        }
        for i in [0u32, 1, 2, 0, 0] {
            bytes.extend_from_slice(&i.to_le_bytes());
        }
        std::fs::write(&source, &bytes).unwrap();
        prepare(&source, dir.path()).unwrap();
        let cached = path(dir.path(), &bytes);
        let (_, _, body, turret) = source_meshes(&bytes).unwrap();
        for (actual, expected) in load(&cached).unwrap().iter().zip(reduced(&body, &turret)) {
            assert_eq!(actual.positions, expected.positions);
            assert_eq!(actual.normals, expected.normals);
            assert_eq!(actual.colors, expected.colors);
            assert_eq!(actual.indices, expected.indices);
        }
        std::fs::write(&cached, b"partial").unwrap();
        assert!(load(&cached).is_none());
        prepare(&source, dir.path()).unwrap();
        assert!(load(&cached).is_some());
        bytes[31] ^= 1;
        assert!(load(&path(dir.path(), &bytes)).is_none());
    }
}
