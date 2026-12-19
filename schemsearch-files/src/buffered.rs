//! Borrow tag payloads from the inflated member. Validate even skipped
//! fields so malformed input still goes through the streaming error path.
use super::{decode_varints, BlockEntity, SpongeSchematic};
use nbt::CompoundTag;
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

    fn entities(&mut self) -> Option<Vec<BlockEntity>> {
        let item = self.byte()?;
        let n = self.len()?;
        if n != 0 && item != 10 {
            return None;
        }
        let mut entities = Vec::new();
        for _ in 0..n {
            let (mut id, mut pos) = (None, None);
            loop {
                let kind = self.byte()?;
                if kind == 0 {
                    break;
                }
                match (self.string()?, kind) {
                    ("Id", 8) => id = Some(self.string()?.to_owned()),
                    ("Pos", 11) => pos = Some(self.position()?),
                    ("Id" | "Pos", _) => return None,
                    _ => self.skip(kind, 1)?,
                }
            }
            entities.push(BlockEntity { id: id?, pos: pos? });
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
    // Match from_tag's version inference and its wrapped v3 layout.
    let version = match root.0.get("Version") {
        Some(_) => root.get("Version", 3)?.int()?,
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
            schematic = root.get("Schematic", 10)?.fields()?;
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
        b.get(entities, 9)?.entities()?
    } else {
        Vec::new()
    };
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
        offset: s.get("Offset", 11)?.position()?,
        palette_max,
        palette,
        block_data: decode_varints(data.take(len)?, true)?,
        block_entities,
        entities: None,
    })
}
