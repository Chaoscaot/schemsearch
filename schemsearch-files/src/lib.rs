/*
 * Copyright (C) 2023  Chaoscaot
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published
 * by the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <https://www.gnu.org/licenses/>.
 */

mod buffered;

use nbt::{CompoundTag, Tag};
use std::collections::hash_map::HashMap;
use std::io::Read;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct SpongeSchematic {
    pub data_version: i32,
    pub metadata: CompoundTag,
    pub width: u16,
    pub height: u16,
    pub length: u16,
    pub offset: [i32; 3],
    pub palette_max: i32,
    pub palette: HashMap<String, i32>,
    pub block_data: Vec<i32>,
    pub block_entities: Vec<BlockEntity>,
    pub entities: Option<Vec<Entity>>,
}

#[derive(Clone, Debug)]
pub struct BlockContainer {
    pub palette: HashMap<String, i32>,
    pub block_data: Vec<i32>,
    pub block_entities: Vec<BlockEntity>,
}

#[derive(Debug, Clone)]
pub struct BlockEntity {
    pub id: String,
    pub pos: [i32; 3],
    pub data: CompoundTag,
}

#[derive(Debug, Clone)]
pub struct BlockEntityV3 {
    pub id: String,
    pub pos: [i32; 3],
    pub data: HashMap<String, Tag>,
}

#[derive(Debug, Clone)]
pub struct Entity {
    pub id: String,
    pub pos: [f64; 3],
    pub data: CompoundTag,
}

impl SpongeSchematic {
    const MAX_BUFFERED_COMPRESSED: u64 = 64 * 1024 * 1024;
    const MAX_BUFFERED_RAW: usize = 256 * 1024 * 1024;

    pub fn load_data<R>(data: &mut R) -> Result<SpongeSchematic, String>
    where
        R: Read,
    {
        Self::from_tag(nbt::decode::read_gzip_compound_tag(data).map_err(|e| e.to_string())?)
    }

    pub fn load_bytes(bytes: &[u8]) -> Result<SpongeSchematic, String> {
        Self::load_bytes_with_limit(bytes, Self::MAX_BUFFERED_RAW)
    }

    fn load_bytes_with_limit(bytes: &[u8], max_raw: usize) -> Result<SpongeSchematic, String> {
        // Streaming NBT can finish before the gzip trailer.
        // Fall back to streaming decode on failure to preserve that behaviour.
        if bytes.len() as u64 <= Self::MAX_BUFFERED_COMPRESSED {
            if let Some(schematic) = Self::buffered_with_limit(bytes, max_raw) {
                return Ok(schematic);
            }
        }
        Self::streaming(bytes)
    }

    fn buffered_with_limit(bytes: &[u8], max_raw: usize) -> Option<Self> {
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(bytes)
            .take(max_raw as u64 + 1)
            .read_to_end(&mut raw)
            .ok()?;
        if raw.len() > max_raw {
            return None;
        }
        buffered::decode(&raw)
    }

    fn streaming(mut bytes: &[u8]) -> Result<Self, String> {
        Self::from_tag(nbt::decode::read_gzip_compound_tag(&mut bytes).map_err(|e| e.to_string())?)
    }

    fn from_tag(nbt: CompoundTag) -> Result<Self, String> {
        let version = match nbt.get_i32("Version") {
            Ok(v) => v,
            Err(_) => {
                if let Ok(schem) = nbt.get_compound_tag("Schematic") {
                    if let Ok(v) = schem.get_i32("Version") {
                        v
                    } else if schem.contains_key("Blocks") {
                        3
                    } else {
                        -1
                    }
                } else if nbt.contains_key("Blocks") {
                    3
                } else if nbt.contains_key("BlockEntities") {
                    2
                } else if nbt.contains_key("TileEntities") {
                    1
                } else {
                    -1
                }
            }
        };

        match version {
            1 => SpongeSchematic::from_nbt_1(nbt),
            2 => SpongeSchematic::from_nbt_2(nbt),
            3 => SpongeSchematic::from_nbt_3(
                nbt.get_compound_tag("Schematic")
                    .map_err(|e| e.to_string())?,
            ),
            _ => Err("Invalid schematic: Unknown Version".to_string()),
        }
    }

    pub fn load(path: &PathBuf) -> Result<SpongeSchematic, String> {
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        if let Ok(meta) = file.metadata() {
            if meta.is_file() && meta.len() <= Self::MAX_BUFFERED_COMPRESSED {
                let mut bytes = Vec::with_capacity(meta.len() as usize);
                match file
                    .by_ref()
                    .take(Self::MAX_BUFFERED_COMPRESSED + 1)
                    .read_to_end(&mut bytes)
                {
                    Ok(_) => {
                        if bytes.len() as u64 <= Self::MAX_BUFFERED_COMPRESSED {
                            return Self::load_bytes(&bytes);
                        }
                        let mut chained = bytes.as_slice().chain(file);
                        return Self::load_data(&mut chained);
                    }
                    Err(err) => return Self::streaming(&bytes).map_err(|_| err.to_string()),
                }
            }
        }
        Self::load_data(&mut file)
    }

    pub fn from_nbt_1(nbt: CompoundTag) -> Result<Self, String> {
        Ok(Self {
            data_version: 0,
            metadata: nbt
                .get_compound_tag("Metadata")
                .map(|v| v.clone())
                .unwrap_or_else(|_| CompoundTag::new()),
            width: nbt.get_i16("Width").map_err(|e| e.to_string())? as u16,
            height: nbt.get_i16("Height").map_err(|e| e.to_string())? as u16,
            length: nbt.get_i16("Length").map_err(|e| e.to_string())? as u16,
            offset: if nbt.contains_key("Offset") {
                read_offset(nbt.get_i32_vec("Offset").map_err(|e| e.to_string())?)?
            } else {
                [0, 0, 0]
            },
            palette_max: nbt.get_i32("PaletteMax").map_err(|e| e.to_string())?,
            palette: read_palette(nbt.get_compound_tag("Palette").map_err(|e| e.to_string())?),
            block_data: read_blocks(nbt.get_i8_vec("BlockData").map_err(|e| e.to_string())?),
            block_entities: read_tile_entities(
                nbt.get_compound_tag_vec("TileEntities")
                    .unwrap_or_else(|_| vec![]),
                false,
            )?,
            entities: None,
        })
    }

    pub fn from_nbt_2(nbt: CompoundTag) -> Result<Self, String> {
        let metadata = nbt
            .get_compound_tag("Metadata")
            .map(|v| v.clone())
            .unwrap_or_else(|_| CompoundTag::new());
        let offset = if nbt.contains_key("Offset") {
            read_offset(nbt.get_i32_vec("Offset").map_err(|e| e.to_string())?)?
        } else {
            [0, 0, 0]
        };
        let mut entities = if nbt.contains_key("Entities") {
            Some(read_entities(
                nbt.get_compound_tag_vec("Entities")
                    .map_err(|e| e.to_string())?,
                false,
            )?)
        } else {
            None
        };
        if let Some(entities) = &mut entities {
            normalize_v2_entity_positions(entities, offset, &metadata);
        }
        Ok(Self {
            data_version: nbt.get_i32("DataVersion").map_err(|e| e.to_string())?,
            metadata,
            width: nbt.get_i16("Width").map_err(|e| e.to_string())? as u16,
            height: nbt.get_i16("Height").map_err(|e| e.to_string())? as u16,
            length: nbt.get_i16("Length").map_err(|e| e.to_string())? as u16,
            offset,
            palette_max: nbt.get_i32("PaletteMax").map_err(|e| e.to_string())?,
            palette: read_palette(nbt.get_compound_tag("Palette").map_err(|e| e.to_string())?),
            block_data: read_blocks(nbt.get_i8_vec("BlockData").map_err(|e| e.to_string())?),
            block_entities: read_tile_entities(
                nbt.get_compound_tag_vec("BlockEntities")
                    .unwrap_or_else(|_| vec![]),
                false,
            )?,
            entities,
        })
    }

    pub fn from_nbt_3(nbt: &CompoundTag) -> Result<Self, String> {
        let blocks = nbt.get_compound_tag("Blocks").map_err(|e| e.to_string())?;
        let entities = if nbt.contains_key("Entities") {
            Some(read_entities(
                nbt.get_compound_tag_vec("Entities")
                    .map_err(|e| e.to_string())?,
                true,
            )?)
        } else {
            None
        };
        Ok(Self {
            data_version: nbt.get_i32("DataVersion").map_err(|e| e.to_string())?,
            metadata: nbt
                .get_compound_tag("Metadata")
                .map(|v| v.clone())
                .unwrap_or_else(|_| CompoundTag::new()),
            width: nbt.get_i16("Width").map_err(|e| e.to_string())? as u16,
            height: nbt.get_i16("Height").map_err(|e| e.to_string())? as u16,
            length: nbt.get_i16("Length").map_err(|e| e.to_string())? as u16,
            offset: if nbt.contains_key("Offset") {
                read_offset(nbt.get_i32_vec("Offset").map_err(|e| e.to_string())?)?
            } else {
                [0, 0, 0]
            },
            palette_max: compute_palette_max(
                blocks
                    .get_compound_tag("Palette")
                    .map_err(|e| e.to_string())?,
            ) + 1,
            palette: read_palette(
                blocks
                    .get_compound_tag("Palette")
                    .map_err(|e| e.to_string())?,
            ),
            block_data: read_blocks(blocks.get_i8_vec("Data").map_err(|e| e.to_string())?),
            block_entities: read_tile_entities(
                blocks
                    .get_compound_tag_vec("BlockEntities")
                    .unwrap_or_else(|_| vec![]),
                true,
            )?,
            entities,
        })
    }
}

fn read_tile_entities(tag: Vec<&CompoundTag>, v3: bool) -> Result<Vec<BlockEntity>, String> {
    let mut tile_entities = Vec::with_capacity(tag.len());
    for t in tag {
        let id = t.get_str("Id").map_err(|e| e.to_string())?.to_string();
        let pos = read_offset(t.get("Pos").map_err(|e| e.to_string())?)?;
        let data = if v3 {
            if t.contains_key("Data") {
                t.get_compound_tag("Data")
                    .map_err(|e| e.to_string())?
                    .clone()
            } else {
                CompoundTag::new()
            }
        } else {
            let mut data = CompoundTag::new();
            for (key, value) in t.iter() {
                if key != "Id" && key != "Pos" {
                    data.insert(key.clone(), value.clone());
                }
            }
            data
        };
        tile_entities.push(BlockEntity { id, pos, data });
    }
    Ok(tile_entities)
}

fn read_entities(tag: Vec<&CompoundTag>, v3: bool) -> Result<Vec<Entity>, String> {
    let mut entities = Vec::with_capacity(tag.len());
    for t in tag {
        let (id_key, id) = if t.contains_key("Id") {
            ("Id", t.get_str("Id").map_err(|e| e.to_string())?.to_string())
        } else {
            ("id", t.get_str("id").map_err(|e| e.to_string())?.to_string())
        };
        let pos = read_entity_pos(t.get_f64_vec("Pos").map_err(|e| e.to_string())?)?;
        let data = if v3 {
            if t.contains_key("Data") {
                t.get_compound_tag("Data")
                    .map_err(|e| e.to_string())?
                    .clone()
            } else {
                CompoundTag::new()
            }
        } else {
            let mut data = CompoundTag::new();
            for (key, value) in t.iter() {
                if key != id_key && key != "Pos" {
                    data.insert(key.clone(), value.clone());
                }
            }
            data
        };
        entities.push(Entity { id, pos, data });
    }
    Ok(entities)
}

#[inline]
fn read_entity_pos(pos: Vec<f64>) -> Result<[f64; 3], String> {
    match pos.len() {
        3 => Ok([pos[0], pos[1], pos[2]]),
        _ => Err("Invalid schematic: read_entity_pos wrong length".to_string()),
    }
}

/// WorldEdit and FAWE write Sponge v2 `Entities[*].Pos` in world coordinates
/// (`Offset + rel_pos`), while Sponge v3 and spec-strict v2 write relative
/// coordinates. Convert WorldEdit/FAWE v2 exports into schematic-relative space.
pub(crate) fn normalize_v2_entity_positions(
    entities: &mut [Entity],
    offset: [i32; 3],
    metadata: &CompoundTag,
) {
    if offset == [0, 0, 0] {
        return;
    }
    let is_worldedit = metadata.contains_key("WEOffsetX")
        || metadata.contains_key("WorldEdit")
        || metadata.contains_key("FAWEVersion");
    if !is_worldedit {
        return;
    }
    for entity in entities {
        entity.pos[0] -= f64::from(offset[0]);
        entity.pos[1] -= f64::from(offset[1]);
        entity.pos[2] -= f64::from(offset[2]);
    }
}

#[inline]
fn read_offset(offset: &Vec<i32>) -> Result<[i32; 3], String> {
    match offset.len() {
        3 => Ok([offset[0], offset[1], offset[2]]),
        _ => Err("Invalid schematic: read_offset wrong length".to_string()),
    }
}

#[inline]
fn read_palette(p: &CompoundTag) -> HashMap<String, i32> {
    let mut palette = HashMap::new();
    for (key, value) in p.iter() {
        match value {
            Tag::Int(n) => {
                palette.insert(key.clone(), *n);
            }
            _ => {}
        };
    }
    palette
}

#[inline]
fn compute_palette_max(palette: &CompoundTag) -> i32 {
    palette
        .iter()
        .map(|(_, v)| v)
        .filter_map(|v| match v {
            Tag::Int(n) => Some(*n),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

#[inline]
fn read_blocks(blockdata: &Vec<i8>) -> Vec<i32> {
    read_varint_array(blockdata)
}

#[inline]
pub fn read_varint_array(read: &Vec<i8>) -> Vec<i32> {
    decode_varints(read, false).expect("VarInt too big")
}

// Share the widening loop between borrowed unsigned bytes and the public
// signed-byte API. Streaming historically ignores a partial final ID.
fn decode_varints<T: Copy + Into<i32>>(mut rest: &[T], strict: bool) -> Option<Vec<i32>> {
    let mut data = Vec::with_capacity(rest.len());
    while !rest.is_empty() {
        // Most runs (especially air) consist entirely of one-byte IDs.
        // Widen a whole run at once, always starting at a varint boundary.
        if let Some(chunk) = rest.first_chunk::<16>() {
            if u128::from_ne_bytes(chunk.map(|v| v.into() as u8)) & u128::from_ne_bytes([0x80; 16])
                == 0
            {
                data.extend(chunk.iter().map(|&v| v.into()));
                rest = &rest[16..];
                continue;
            }
        }
        let mut value = 0;
        for shift in (0..=28).step_by(7) {
            let Some((&byte, tail)) = rest.split_first() else {
                return (!strict).then_some(data);
            };
            rest = tail;
            let byte = byte.into() as u8;
            value |= i32::from(byte & 0x7f) << shift;
            if byte < 128 {
                data.push(value);
                break;
            }
            if shift == 28 {
                return None;
            }
        }
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixtures() -> impl Iterator<Item = PathBuf> {
        ["../tests", "../tests/warships", "../tests/wargears"]
            .into_iter()
            .flat_map(|dir| fs::read_dir(dir).unwrap())
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "schem"))
    }

    fn reference_varints(bytes: &[i8]) -> Vec<i32> {
        let mut ids = Vec::new();
        let (mut value, mut shift) = (0, 0);
        for &byte in bytes {
            value |= i32::from(byte & 0x7f) << shift;
            if byte >= 0 {
                ids.push(value);
                value = 0;
                shift = 0;
            } else {
                shift += 7;
            }
        }
        ids
    }

    #[test]
    fn varint_boundaries() {
        for prefix in 0..=32 {
            let mut input = vec![127; prefix];
            input.extend([-128, 1, -1, -1, 127, -1, -1, -1, -1, 15, 0, -128]);
            let mut expected = vec![127; prefix];
            expected.extend([128, 2_097_151, -1, 0]);
            assert_eq!(read_varint_array(&input), expected);
        }
    }

    #[test]
    #[should_panic(expected = "VarInt too big")]
    fn overlong_varint() {
        read_varint_array(&vec![-128; 5]);
    }

    #[test]
    fn buffered_matches_streaming() {
        for path in fixtures() {
            let bytes = fs::read(path).unwrap();
            assert_buffered(&bytes);
        }
    }

    fn assert_buffered(bytes: &[u8]) {
        let a =
            SpongeSchematic::buffered_with_limit(bytes, SpongeSchematic::MAX_BUFFERED_RAW).unwrap();
        let b = SpongeSchematic::streaming(bytes).unwrap();
        assert_eq!(a.data_version, b.data_version);
        let encode = |tag: &CompoundTag| {
            let mut buf = Vec::new();
            nbt::encode::write_compound_tag(&mut buf, tag).unwrap();
            buf
        };
        assert_eq!(encode(&a.metadata), encode(&b.metadata));
        assert_eq!((a.width, a.height, a.length), (b.width, b.height, b.length));
        assert_eq!(a.offset, b.offset);
        assert_eq!(a.palette_max, b.palette_max);
        assert_eq!(a.palette, b.palette);
        assert_eq!(a.block_data, b.block_data);
        let blocks = |s: SpongeSchematic| {
            s.block_entities
                .into_iter()
                .map(|e| (e.id, e.pos, encode(&e.data)))
                .collect::<Vec<_>>()
        };
        let entities = |s: &SpongeSchematic| {
            s.entities.as_ref().map(|v| {
                v.iter()
                    .map(|e| (e.id.clone(), e.pos.map(f64::to_bits), encode(&e.data)))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(entities(&a), entities(&b));
        assert_eq!(blocks(a), blocks(b));
    }

    fn sample(version: i32) -> CompoundTag {
        let mut nested = CompoundTag::new();
        nested.insert("longs", Tag::LongArray(vec![1, -2]));
        nested.insert("BlockData", Tag::ByteArray(vec![99]));
        let mut block_entity = CompoundTag::new();
        block_entity.insert_str("Id", "minecraft:chest");
        block_entity.insert("Pos", Tag::IntArray(vec![1, 0, 0]));
        if version == 3 {
            block_entity.insert_compound_tag("Data", nested.clone());
            block_entity.insert_compound_tag_vec("unrelated", [nested.clone()]);
        } else {
            block_entity.insert_compound_tag_vec("unrelated", [nested.clone()]);
            block_entity.insert_str("CustomName", "loot");
        }
        let mut entity = CompoundTag::new();
        entity.insert_str("Id", "minecraft:armor_stand");
        entity.insert(
            "Pos",
            Tag::List(vec![Tag::Double(1.5), Tag::Double(0.0), Tag::Double(0.25)]),
        );
        if version == 3 {
            entity.insert_compound_tag("Data", nested.clone());
            entity.insert_compound_tag_vec("unrelated", [nested.clone()]);
        } else {
            entity.insert_str("CustomName", "stand");
            entity.insert("NoGravity", 1i8);
        }
        let mut palette = CompoundTag::new();
        palette.insert("minecraft:air", 0i32);
        palette.insert("minecraft:chest", 128i32);
        let mut blocks = CompoundTag::new();
        blocks.insert_compound_tag("Palette", palette);
        blocks.insert(
            if version == 3 { "Data" } else { "BlockData" },
            Tag::ByteArray(vec![0, -128, 1]),
        );
        blocks.insert_compound_tag_vec(
            if version == 1 {
                "TileEntities"
            } else {
                "BlockEntities"
            },
            [block_entity],
        );
        let mut s = if version == 3 {
            let mut s = CompoundTag::new();
            s.insert_compound_tag("Blocks", blocks);
            s
        } else {
            blocks.insert("PaletteMax", 132i32);
            blocks
        };
        s.insert("Width", 2i16);
        s.insert("Length", 1i16);
        s.insert("Height", 1i16);
        s.insert("Offset", Tag::IntArray(vec![-5, 6, 8]));
        s.insert("DataVersion", 1234i32);
        s.insert_compound_tag("Metadata", nested.clone());
        s.insert_compound_tag_vec("Entities", [entity]);
        if version == 3 {
            let mut root = CompoundTag::new();
            root.insert("Version", version);
            root.insert_compound_tag("Schematic", s);
            root
        } else {
            s
        }
    }

    fn gzip(tag: &CompoundTag) -> Vec<u8> {
        let mut bytes = vec![];
        nbt::encode::write_gzip_compound_tag(&mut bytes, tag).unwrap();
        bytes
    }

    #[test]
    fn buffered_versions_and_nested_tags() {
        for version in 1..=3 {
            let mut tag = sample(version);
            assert_buffered(&gzip(&tag));
            tag.insert("Version", version);
            assert_buffered(&gzip(&tag));
        }
        // Inferred v3: root `Blocks` key with no `Version` key.
        let v3 = sample(3);
        let mut inferred_v3 = CompoundTag::new();
        inferred_v3.insert_compound_tag("Blocks", CompoundTag::new());
        inferred_v3.insert_compound_tag(
            "Schematic",
            v3.get_compound_tag("Schematic").unwrap().clone(),
        );
        assert_buffered(&gzip(&inferred_v3));
    }

    #[test]
    fn block_entity_and_entity_variants() {
        // v1 ignores Entities; v2 and v3 parse BlockEntities.data and Entities.
        for version in 1..=3 {
            let tag = sample(version);
            let schem = SpongeSchematic::load_bytes(&gzip(&tag)).unwrap();
            assert_eq!(schem.block_entities.len(), 1);
            assert_eq!(schem.block_entities[0].id, "minecraft:chest");
            assert_eq!(schem.block_entities[0].pos, [1, 0, 0]);
            if version == 3 {
                assert_eq!(
                    schem.block_entities[0].data.get_i8_vec("BlockData").unwrap(),
                    &vec![99]
                );
                assert!(!schem.block_entities[0].data.contains_key("unrelated"));
            } else {
                assert_eq!(
                    schem.block_entities[0].data.get_str("CustomName").unwrap(),
                    "loot"
                );
                assert!(!schem.block_entities[0].data.contains_key("Id"));
                assert!(!schem.block_entities[0].data.contains_key("Pos"));
            }
            if version == 1 {
                assert!(schem.entities.is_none());
            } else {
                let entities = schem.entities.as_ref().unwrap();
                assert_eq!(entities.len(), 1);
                assert_eq!(entities[0].id, "minecraft:armor_stand");
                assert_eq!(entities[0].pos, [1.5, 0.0, 0.25]);
                if version == 3 {
                    assert_eq!(entities[0].data.get_i8_vec("BlockData").unwrap(), &vec![99]);
                } else {
                    assert_eq!(entities[0].data.get_str("CustomName").unwrap(), "stand");
                    assert_eq!(entities[0].data.get_i8("NoGravity").unwrap(), 1);
                }
            }
        }

        let without_key = |src: &CompoundTag, skip: &str| {
            let mut out = CompoundTag::new();
            for (k, v) in src.iter() {
                if k != skip {
                    out.insert(k.clone(), v.clone());
                }
            }
            out
        };
        let with_entities = |version: i32, entities: Option<Tag>| {
            let mut tag = sample(version);
            if version == 3 {
                let mut inner = without_key(tag.get_compound_tag("Schematic").unwrap(), "Entities");
                if let Some(e) = entities {
                    inner.insert("Entities", e);
                }
                tag.insert_compound_tag("Schematic", inner);
                tag
            } else {
                let mut out = without_key(&tag, "Entities");
                if let Some(e) = entities {
                    out.insert("Entities", e);
                }
                out
            }
        };

        // Absent Entities -> None; empty Entities -> Some(vec![]); lowercase "id" fallback works.
        for version in [2, 3] {
            let bytes = gzip(&with_entities(version, None));
            assert_buffered(&bytes);
            assert!(SpongeSchematic::load_bytes(&bytes).unwrap().entities.is_none());

            let bytes = gzip(&with_entities(version, Some(Tag::List(vec![]))));
            assert_buffered(&bytes);
            assert_eq!(
                SpongeSchematic::load_bytes(&bytes)
                    .unwrap()
                    .entities
                    .unwrap()
                    .len(),
                0
            );

            let mut ent = CompoundTag::new();
            ent.insert_str("id", "minecraft:cow");
            ent.insert(
                "Pos",
                Tag::List(vec![Tag::Double(0.5), Tag::Double(1.0), Tag::Double(0.5)]),
            );
            ent.insert("Health", 20.0f32);
            let bytes = gzip(&with_entities(version, Some(Tag::List(vec![Tag::Compound(ent)]))));
            assert_buffered(&bytes);
            let loaded = SpongeSchematic::load_bytes(&bytes).unwrap();
            let entities = loaded.entities.unwrap();
            assert_eq!(entities.len(), 1);
            assert_eq!(entities[0].id, "minecraft:cow");
            assert!(!entities[0].data.contains_key("id"));

            // Malformed entity Pos length -> buffered falls back and streaming errors identically.
            let mut bad_ent = CompoundTag::new();
            bad_ent.insert_str("Id", "minecraft:cow");
            bad_ent.insert("Pos", Tag::List(vec![Tag::Double(0.5), Tag::Double(1.0)]));
            let bytes = gzip(&with_entities(
                version,
                Some(Tag::List(vec![Tag::Compound(bad_ent)])),
            ));
            assert!(SpongeSchematic::buffered_with_limit(&bytes, 65536).is_none());
            assert_eq!(
                SpongeSchematic::load_bytes(&bytes).unwrap_err(),
                SpongeSchematic::streaming(&bytes).unwrap_err()
            );
        }

        // Standard Sponge v3 puts Version inside Schematic (not at outer root).
        let mut std_v3_inner = sample(3).get_compound_tag("Schematic").unwrap().clone();
        std_v3_inner.insert("Version", 3i32);
        let mut std_v3 = CompoundTag::new();
        std_v3.insert_compound_tag("Schematic", std_v3_inner);
        let bytes = gzip(&std_v3);
        assert_buffered(&bytes);
        let loaded = SpongeSchematic::load_bytes(&bytes).unwrap();
        assert_eq!(loaded.block_entities.len(), 1);
        assert_eq!(loaded.entities.as_ref().unwrap().len(), 1);

        // WorldEdit/FAWE v2 exports store entity Pos in world coordinates (Offset + rel_pos);
        // spec-strict v2 (no WE metadata) and v3 (even with WE metadata) store relative Pos.
        let mut we_meta = CompoundTag::new();
        we_meta.insert("WEOffsetX", 0i32);
        we_meta.insert("FAWEVersion", 0i32);
        let mut we_v2 = sample(2); // Offset is [-5, 6, 8], entity Pos is [1.5, 0.0, 0.25]
        we_v2.insert_compound_tag("Metadata", we_meta.clone());
        let bytes = gzip(&we_v2);
        assert_buffered(&bytes);
        let loaded_we_v2 = SpongeSchematic::load_bytes(&bytes).unwrap();
        assert_eq!(
            loaded_we_v2.entities.as_ref().unwrap()[0].pos,
            [6.5, -6.0, -7.75]
        );

        let mut we_v3 = std_v3.clone();
        let mut we_v3_inner = we_v3.get_compound_tag("Schematic").unwrap().clone();
        we_v3_inner.insert_compound_tag("Metadata", we_meta);
        we_v3.insert_compound_tag("Schematic", we_v3_inner);
        let bytes = gzip(&we_v3);
        assert_buffered(&bytes);
        let loaded_we_v3 = SpongeSchematic::load_bytes(&bytes).unwrap();
        assert_eq!(
            loaded_we_v3.entities.as_ref().unwrap()[0].pos,
            [1.5, 0.0, 0.25]
        );

        // Sponge v3 Offset is optional and defaults to [0, 0, 0].
        let mut no_offset_v3 = CompoundTag::new();
        no_offset_v3.insert_compound_tag(
            "Schematic",
            without_key(std_v3.get_compound_tag("Schematic").unwrap(), "Offset"),
        );
        let bytes = gzip(&no_offset_v3);
        assert_buffered(&bytes);
        assert_eq!(SpongeSchematic::load_bytes(&bytes).unwrap().offset, [0, 0, 0]);

        // v3 BlockEntity without Data yields empty CompoundTag; non-compound Data errors.
        let with_v3_be = |be: CompoundTag| {
            let mut tag = sample(3);
            let mut inner = tag.get_compound_tag("Schematic").unwrap().clone();
            let mut blocks = inner.get_compound_tag("Blocks").unwrap().clone();
            blocks.insert_compound_tag_vec("BlockEntities", [be]);
            inner.insert_compound_tag("Blocks", blocks);
            tag.insert_compound_tag("Schematic", inner);
            tag
        };
        let mut be = CompoundTag::new();
        be.insert_str("Id", "minecraft:daylight_detector");
        be.insert("Pos", Tag::IntArray(vec![0, 0, 0]));
        let bytes = gzip(&with_v3_be(be.clone()));
        assert_buffered(&bytes);
        assert!(SpongeSchematic::load_bytes(&bytes).unwrap().block_entities[0]
            .data
            .is_empty());

        be.insert("Data", 42i32);
        let bytes = gzip(&with_v3_be(be));
        assert!(SpongeSchematic::buffered_with_limit(&bytes, 65536).is_none());
        assert_eq!(
            SpongeSchematic::load_bytes(&bytes).unwrap_err(),
            SpongeSchematic::streaming(&bytes).unwrap_err()
        );
    }

    #[test]
    fn buffered_malformed_and_deep_fallback() {
        let mut deep = CompoundTag::new();
        for _ in 0..65 {
            let mut parent = CompoundTag::new();
            parent.insert_compound_tag("inner", deep);
            deep = parent;
        }
        let mut tag = sample(2);
        tag.insert_compound_tag("extra", deep);
        let mut partial = sample(1);
        partial.insert("BlockData", Tag::ByteArray(vec![1, -128]));
        for bytes in [gzip(&tag), gzip(&partial)] {
            assert!(SpongeSchematic::buffered_with_limit(&bytes, 65536).is_none());
            let actual = SpongeSchematic::load_bytes(&bytes).unwrap();
            let expected = SpongeSchematic::streaming(&bytes).unwrap();
            assert_eq!(actual.block_data, expected.block_data);
        }
        use std::io::Write;
        let mut raw = vec![];
        nbt::encode::write_compound_tag(&mut raw, &sample(2)).unwrap();
        raw.pop(); // replace the compound end with a malformed tag
        for suffix in [
            &[13, 0, 0][..],
            &[7, 0, 0, 127, 255, 255, 255],
            &[9, 0, 0, 10, 0, 0, 0, 1],
        ] {
            let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            encoder.write_all(&raw).unwrap();
            encoder.write_all(suffix).unwrap();
            let bytes = encoder.finish().unwrap();
            assert!(SpongeSchematic::buffered_with_limit(&bytes, 65536).is_none());
            assert_eq!(
                SpongeSchematic::load_bytes(&bytes).unwrap_err(),
                SpongeSchematic::streaming(&bytes).unwrap_err()
            );
        }
    }

    #[test]
    fn truncated_gzip() {
        for path in fixtures() {
            let bytes = fs::read(path).unwrap();
            for len in [0, bytes.len() / 2, bytes.len() - 4] {
                let partial = &bytes[..len];
                assert_eq!(
                    SpongeSchematic::load_bytes(partial).err(),
                    SpongeSchematic::streaming(partial).err()
                );
            }
        }
    }

    #[test]
    fn load_data_does_not_wait_for_eof() {
        struct NonEofReader<'a> {
            data: &'a [u8],
            pos: usize,
        }
        impl Read for NonEofReader<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.pos >= self.data.len() {
                    panic!("load_data kept reading past complete gzip member");
                }
                let n = (self.data.len() - self.pos).min(buf.len());
                buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
                self.pos += n;
                Ok(n)
            }
        }

        let bytes = fs::read("../tests/Pattern.schem").unwrap();
        let mut reader = NonEofReader {
            data: &bytes,
            pos: 0,
        };
        let loaded = SpongeSchematic::load_data(&mut reader).unwrap();
        let expected = SpongeSchematic::load_bytes(&bytes).unwrap();
        assert_eq!(loaded.block_data, expected.block_data);
    }

    #[test]
    fn buffered_limit_falls_back_to_streaming() {
        let bytes = fs::read("../tests/simple.schem").unwrap();
        assert!(SpongeSchematic::buffered_with_limit(&bytes, 16).is_none());
        let expected = SpongeSchematic::streaming(&bytes).unwrap();
        let loaded = SpongeSchematic::load_bytes_with_limit(&bytes, 16).unwrap();
        assert_eq!(loaded.block_data, expected.block_data);
    }

    #[test]
    #[ignore = "release loader timings"]
    fn profile_warships() {
        use std::time::{Duration, Instant};
        for path in fixtures().filter(|p| p.starts_with("../tests/warships")) {
            let bytes = fs::read(&path).unwrap();
            let mut times = Vec::new();
            let tag = nbt::decode::read_gzip_compound_tag(&mut bytes.as_slice()).unwrap();
            let block_data = tag.get_i8_vec("BlockData").unwrap();
            let expected = reference_varints(block_data);
            for _ in 0..15 {
                let start = Instant::now();
                let mut raw = Vec::new();
                flate2::read::GzDecoder::new(bytes.as_slice())
                    .read_to_end(&mut raw)
                    .unwrap();
                let inflate = start.elapsed();
                let tag = nbt::decode::read_compound_tag(&mut raw.as_slice()).unwrap();
                let decode = start.elapsed();
                let s = SpongeSchematic::from_tag(tag).unwrap();
                std::hint::black_box(&s);
                let fields = start.elapsed() - decode;
                drop(s);
                let varint_start = Instant::now();
                let ids = read_varint_array(block_data);
                std::hint::black_box(&ids);
                let varint = varint_start.elapsed();
                assert_eq!(ids, expected);
                times.push([decode + fields, inflate, decode - inflate, fields, varint]);
            }
            times.sort();
            println!(
                "{} total/inflate/nbt/fields incl varints/varints alone (ms) {:?}",
                path.display(),
                times[7].map(|d: Duration| d.as_secs_f64() * 1000.)
            );
        }
    }
}
