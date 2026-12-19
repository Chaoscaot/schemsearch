use nbt::{CompoundTag, Tag};
use schemsearch_files::{BlockEntity, Entity, SpongeSchematic};
use std::collections::HashMap;

/// Canonical, order-independent representation of an NBT value for equality and hashing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<NbtValue>),
    Compound(Vec<(String, NbtValue)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl NbtValue {
    fn from_tag(tag: &Tag) -> Self {
        match tag {
            Tag::Byte(v) => Self::Byte(*v),
            Tag::Short(v) => Self::Short(*v),
            Tag::Int(v) => Self::Int(*v),
            Tag::Long(v) => Self::Long(*v),
            Tag::Float(v) => Self::Float(canonical_f32(*v)),
            Tag::Double(v) => Self::Double(canonical_f64(*v)),
            Tag::ByteArray(v) => Self::ByteArray(v.clone()),
            Tag::String(v) => Self::String(v.clone()),
            Tag::List(v) => Self::List(v.iter().map(Self::from_tag).collect()),
            Tag::Compound(c) => Self::Compound(canonical_compound(c, &[])),
            Tag::IntArray(v) => Self::IntArray(v.clone()),
            Tag::LongArray(v) => Self::LongArray(v.clone()),
        }
    }
}

fn canonical_f32(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else if v.is_nan() {
        f32::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

fn canonical_f64(v: f64) -> u64 {
    if v == 0.0 {
        0.0f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

fn canonical_compound(compound: &CompoundTag, ignore_top_level: &[&str]) -> Vec<(String, NbtValue)> {
    let mut entries: Vec<(String, NbtValue)> = compound
        .iter()
        .filter(|(k, _)| !ignore_top_level.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), NbtValue::from_tag(v)))
        .collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    entries
}

/// Top-level fields in block entity data that duplicate position/ID or vary on chunk save/load.
const IGNORED_BLOCK_ENTITY_KEYS: &[&str] = &["Id", "id", "Pos", "x", "y", "z", "keepPacked"];

/// Top-level fields in entity data that vary per instance/paste or hold absolute world coordinates.
const IGNORED_ENTITY_KEYS: &[&str] = &[
    "Id",
    "id",
    "Pos",
    "UUID",
    "UUIDMost",
    "UUIDLeast",
    "WorldUUIDMost",
    "WorldUUIDLeast",
    "Motion",
    "FallDistance",
    "Fire",
    "Air",
    "OnGround",
    "PortalCooldown",
    "TileX",
    "TileY",
    "TileZ",
    "block_pos",
    "SleepingX",
    "SleepingY",
    "SleepingZ",
    "Paper.Origin",
    "Paper.SpawnReason",
    "Spigot.ticksLived",
    "Bukkit.updateLevel",
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct BlockEntityKey {
    id: String,
    data: Vec<(String, NbtValue)>,
}

impl BlockEntityKey {
    pub(super) fn from_block_entity(be: &BlockEntity) -> Self {
        Self {
            id: be.id.clone(),
            data: canonical_compound(&be.data, IGNORED_BLOCK_ENTITY_KEYS),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct EntityKey {
    id: String,
    data: Vec<(String, NbtValue)>,
}

impl EntityKey {
    pub(super) fn from_entity(entity: &Entity) -> Self {
        Self {
            id: entity.id.clone(),
            data: canonical_compound(&entity.data, IGNORED_ENTITY_KEYS),
        }
    }
}

/// Map valid in-bounds block entities to their flat voxel index (`x + w * (z + y * l)`)
/// without cloning NBT data. Duplicate positions keep the last entry.
pub(super) fn index_block_entity_refs(schem: &SpongeSchematic) -> HashMap<usize, &BlockEntity> {
    let mut map = HashMap::new();
    let (w, h, l) = (
        usize::from(schem.width),
        usize::from(schem.height),
        usize::from(schem.length),
    );
    let Some(volume) = w.checked_mul(l).and_then(|v| v.checked_mul(h)) else {
        return map;
    };
    let limit = volume.min(schem.block_data.len());
    for be in &schem.block_entities {
        let [x, y, z] = be.pos;
        if x < 0 || y < 0 || z < 0 {
            continue;
        }
        let (x, y, z) = (x as usize, y as usize, z as usize);
        if x >= w || y >= h || z >= l {
            continue;
        }
        let idx = x + w * (z + y * l);
        if idx < limit {
            map.insert(idx, be);
        }
    }
    map
}

/// Map valid in-bounds block entities to canonical keys. Duplicate positions keep the last entry.
pub(super) fn index_block_entities(schem: &SpongeSchematic) -> HashMap<usize, BlockEntityKey> {
    index_block_entity_refs(schem)
        .into_iter()
        .map(|(idx, be)| (idx, BlockEntityKey::from_block_entity(be)))
        .collect()
}
