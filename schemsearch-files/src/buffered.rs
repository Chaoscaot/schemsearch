//! Borrow tag payloads from the inflated member. Validate even skipped
//! fields so malformed input still goes through the streaming error path.
use super::{decode_varints, normalize_v2_entity_positions, BlockEntity, Entity, SpongeSchematic};
use nbt::{CompoundTag, Tag};
use std::collections::HashMap;

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(bytes)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn short(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }

    fn int(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn long(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn len(&mut self) -> Option<usize> {
        self.int()?.try_into().ok()
    }

    fn string(&mut self) -> Option<&'a str> {
        let n = self.short()?;
        std::str::from_utf8(self.take(n.into())?).ok()
    }

    fn position(&mut self) -> Option<[i32; 3]> {
        if self.len()? != 3 {
            return None;
        }
        Some([self.int()?, self.int()?, self.int()?])
    }

    fn entity_pos(&mut self) -> Option<[f64; 3]> {
        if self.byte()? != 6 || self.len()? != 3 {
            return None;
        }
        Some([
            f64::from_bits(self.long()? as u64),
            f64::from_bits(self.long()? as u64),
            f64::from_bits(self.long()? as u64),
        ])
    }

    fn read_tag(&mut self, kind: u8, name: Option<&str>, depth: usize) -> Option<Tag> {
        if depth > 64 {
            return None;
        }
        Some(match kind {
            1 => Tag::Byte(self.byte()? as i8),
            2 => Tag::Short(self.short()? as i16),
            3 => Tag::Int(self.int()?),
            4 => Tag::Long(self.long()?),
            5 => Tag::Float(f32::from_bits(self.int()? as u32)),
            6 => Tag::Double(f64::from_bits(self.long()? as u64)),
            7 => {
                let n = self.len()?;
                Tag::ByteArray(self.take(n)?.iter().map(|&b| b as i8).collect())
            }
            8 => Tag::String(self.string()?.to_owned()),
            9 => {
                let item = self.byte()?;
                let count = self.len()?;
                if item > 12 || (item == 0 && count != 0) || count > self.0.len() {
                    return None;
                }
                let mut list = Vec::with_capacity(count);
                for _ in 0..count {
                    list.push(self.read_tag(item, None, depth + 1)?);
                }
                Tag::List(list)
            }
            10 => Tag::Compound(self.read_compound(name, depth + 1)?),
            11 => {
                let n = self.len()?;
                let bytes = self.take(n.checked_mul(4)?)?;
                Tag::IntArray(
                    bytes
                        .chunks_exact(4)
                        .map(|c| i32::from_be_bytes(c.try_into().unwrap()))
                        .collect(),
                )
            }
            12 => {
                let n = self.len()?;
                let bytes = self.take(n.checked_mul(8)?)?;
                Tag::LongArray(
                    bytes
                        .chunks_exact(8)
                        .map(|c| i64::from_be_bytes(c.try_into().unwrap()))
                        .collect(),
                )
            }
            _ => return None,
        })
    }

    fn read_compound(&mut self, name: Option<&str>, depth: usize) -> Option<CompoundTag> {
        if depth > 64 {
            return None;
        }
        let mut compound = match name {
            Some(name) => CompoundTag::named(name),
            None => CompoundTag::new(),
        };
        loop {
            let kind = self.byte()?;
            if kind == 0 {
                return Some(compound);
            }
            let field_name = self.string()?;
            let value = self.read_tag(kind, Some(field_name), depth + 1)?;
            compound.insert(field_name.to_owned(), value);
        }
    }

    fn skip(&mut self, kind: u8, depth: usize) -> Option<()> {
        if depth > 64 {
            return None;
        }
        let bytes = match kind {
            1 => 1,
            2 => 2,
            3 | 5 => 4,
            4 | 6 => 8,
            7 => self.len()?,
            8 => self.short()?.into(),
            9 => {
                let item = self.byte()?;
                let count = self.len()?;
                if item > 12 || (item == 0 && count != 0) || count > self.0.len() {
                    return None;
                }
                for _ in 0..count {
                    self.skip(item, depth + 1)?;
                }
                return Some(());
            }
            10 => loop {
                let tag = self.byte()?;
                if tag == 0 {
                    return Some(());
                }
                self.string()?;
                self.skip(tag, depth + 1)?;
            },
            11 => self.len()?.checked_mul(4)?,
            12 => self.len()?.checked_mul(8)?,
            _ => return None,
        };
        self.take(bytes)?;
        Some(())
    }

    // Only index the outer compounds. Arrays, lists and nested compounds
    // are slices, including the original header for named Metadata.
    fn fields(&mut self) -> Option<Fields<'a>> {
        let mut fields = HashMap::new();
        loop {
            let start = self.0;
            let kind = self.byte()?;
            if kind == 0 {
                return Some(Fields(fields));
            }
            let name = self.string()?;
            let payload = self.0;
            self.skip(kind, 1)?;
            if !matches!(
                name,
                "Version"
                    | "DataVersion"
                    | "Schematic"
                    | "Blocks"
                    | "Width"
                    | "Height"
                    | "Length"
                    | "Offset"
                    | "Metadata"
                    | "Palette"
                    | "PaletteMax"
                    | "Data"
                    | "BlockData"
                    | "BlockEntities"
                    | "TileEntities"
                    | "Entities"
            ) {
                continue;
            }
            let field = Field {
                kind,
                named: &start[..start.len() - self.0.len()],
                payload: &payload[..payload.len() - self.0.len()],
            };
            if fields.insert(name, field).is_some() {
                return None;
            }
        }
    }

    fn palette(&mut self) -> Option<HashMap<String, i32>> {
        let mut palette = HashMap::new();
        loop {
            match self.byte()? {
                0 => return Some(palette),
                3 => palette.insert(self.string()?.to_owned(), self.int()?),
                _ => return None,
            };
        }
    }

    fn block_entities(&mut self, v3: bool) -> Option<Vec<BlockEntity>> {
        let item = self.byte()?;
        let n = self.len()?;
        if n != 0 && item != 10 {
            return None;
        }
        let mut entities = Vec::with_capacity(n);
        for _ in 0..n {
            let (mut id, mut pos, mut data) = (None, None, CompoundTag::new());
            loop {
                let kind = self.byte()?;
                if kind == 0 {
                    break;
                }
                let name = self.string()?;
                match (name, kind) {
                    ("Id", 8) => id = Some(self.string()?.to_owned()),
                    ("Pos", 11) => pos = Some(self.position()?),
                    ("Id" | "Pos", _) => return None,
                    ("Data", 10) if v3 => data = self.read_compound(Some("Data"), 1)?,
                    ("Data", _) if v3 => return None,
                    _ if v3 => self.skip(kind, 1)?,
                    _ => {
                        let tag = self.read_tag(kind, Some(name), 1)?;
                        data.insert(name.to_owned(), tag);
                    }
                }
            }
            entities.push(BlockEntity {
                id: id?,
                pos: pos?,
                data,
            });
        }
        Some(entities)
    }

    fn entities(&mut self, v3: bool) -> Option<Vec<Entity>> {
        let item = self.byte()?;
        let n = self.len()?;
        if n != 0 && item != 10 {
            return None;
        }
        let mut entities = Vec::with_capacity(n);
        for _ in 0..n {
            let (mut id, mut lower_id, mut pos, mut data) =
                (None, None, None, CompoundTag::new());
            loop {
                let kind = self.byte()?;
                if kind == 0 {
                    break;
                }
                let name = self.string()?;
                match (name, kind) {
                    ("Id", 8) => id = Some(self.string()?.to_owned()),
                    ("id", 8) => lower_id = Some(self.string()?.to_owned()),
                    ("Pos", 9) => pos = Some(self.entity_pos()?),
                    ("Id" | "Pos", _) => return None,
                    ("Data", 10) if v3 => data = self.read_compound(Some("Data"), 1)?,
                    ("Data", _) if v3 => return None,
                    _ if v3 => self.skip(kind, 1)?,
                    _ => {
                        let tag = self.read_tag(kind, Some(name), 1)?;
                        data.insert(name.to_owned(), tag);
                    }
                }
            }
            // If both "Id" and "id" exist in v2, streaming keeps "id" in its original position
            // inside `data`; fall back to streaming to preserve exact tag order.
            if id.is_some() && lower_id.is_some() && !v3 {
                return None;
            }
            let id = id.or(lower_id)?;
            entities.push(Entity {
                id,
                pos: pos?,
                data,
            });
        }
        Some(entities)
    }
}

struct Field<'a> {
    kind: u8,
    named: &'a [u8],
    payload: &'a [u8],
}

struct Fields<'a>(HashMap<&'a str, Field<'a>>);

impl<'a> Fields<'a> {
    fn get(&self, name: &str, kind: u8) -> Option<Cursor<'a>> {
        let field = self.0.get(name)?;
        (field.kind == kind).then_some(Cursor(field.payload))
    }
}

pub(super) fn decode(raw: &[u8]) -> Option<SpongeSchematic> {
    let mut reader = Cursor(raw);
    if reader.byte()? != 10 {
        return None;
    }
    reader.string()?;
    let root = reader.fields()?;
    // Match from_tag's version detection, supporting standard Sponge v3 (Version inside Schematic)
    // as well as legacy wrapped v3 (Version at outer root).
    let mut schematic_fields = None;
    let version = match root.0.get("Version") {
        Some(_) => root.get("Version", 3)?.int()?,
        None if root.0.contains_key("Schematic") => {
            let inner = root.get("Schematic", 10)?.fields()?;
            let v = match inner.0.get("Version") {
                Some(_) => inner.get("Version", 3)?.int()?,
                None if inner.0.contains_key("Blocks") => 3,
                None => return None,
            };
            schematic_fields = Some(inner);
            v
        }
        None if root.0.contains_key("Blocks") => 3,
        None if root.0.contains_key("BlockEntities") => 2,
        None if root.0.contains_key("TileEntities") => 1,
        None => return None,
    };
    let schematic;
    let blocks;
    let (s, b, array, entities) = match version {
        1 => (&root, &root, "BlockData", "TileEntities"),
        2 => (&root, &root, "BlockData", "BlockEntities"),
        3 => {
            schematic = match schematic_fields {
                Some(inner) => inner,
                None => root.get("Schematic", 10)?.fields()?,
            };
            blocks = schematic.get("Blocks", 10)?.fields()?;
            (&schematic, &blocks, "Data", "BlockEntities")
        }
        _ => return None,
    };
    let metadata = match s.0.get("Metadata") {
        None => CompoundTag::new(),
        Some(field) if field.kind == 10 => {
            let mut named = field.named;
            nbt::decode::read_compound_tag(&mut named).ok()?
        }
        _ => return None,
    };
    let offset = if !s.0.contains_key("Offset") {
        [0, 0, 0]
    } else {
        s.get("Offset", 11)?.position()?
    };
    let palette = b.get("Palette", 10)?.palette()?;
    let palette_max = if version == 3 {
        palette
            .values()
            .copied()
            .max()
            .unwrap_or(0)
            .checked_add(1)?
    } else {
        s.get("PaletteMax", 3)?.int()?
    };
    let block_entities = if b.0.contains_key(entities) {
        b.get(entities, 9)?.block_entities(version == 3)?
    } else {
        Vec::new()
    };
    let mut parsed_entities = if version != 1 && s.0.contains_key("Entities") {
        Some(s.get("Entities", 9)?.entities(version == 3)?)
    } else {
        None
    };
    if version == 2 {
        if let Some(entities) = &mut parsed_entities {
            normalize_v2_entity_positions(entities, offset, &metadata);
        }
    }
    let mut data = b.get(array, 7)?;
    let len = data.len()?;
    Some(SpongeSchematic {
        data_version: if version == 1 {
            0
        } else {
            s.get("DataVersion", 3)?.int()?
        },
        metadata,
        width: s.get("Width", 2)?.short()?,
        height: s.get("Height", 2)?.short()?,
        length: s.get("Length", 2)?.short()?,
        offset,
        palette_max,
        palette,
        block_data: decode_varints(data.take(len)?, true)?,
        block_entities,
        entities: parsed_entities,
    })
}
