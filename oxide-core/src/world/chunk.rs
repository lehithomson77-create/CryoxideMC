//! The loaded world: chunks of 16×16 columns, split into 16×16×16 sections
//! of block-state ids, read from the server's chunk packets.

use std::collections::HashMap;

use crate::proto::wire::{Reader, WireError, WireResult};

pub const SECTION_VOLUME: usize = 4096;

pub type Section = Box<[u16; SECTION_VOLUME]>;

#[derive(Default)]
pub struct Chunk {
    /// One per 16-block slice, bottom first. `None` is all air.
    pub sections: Vec<Option<Section>>,
    /// Sky light and block light, one 2048-byte array of 4-bit levels per
    /// light section: one below the world, one per section, one above.
    /// `None`: not sent (sky counts as full, block light as dark).
    pub sky: Vec<Option<Box<[u8]>>>,
    pub block_light: Vec<Option<Box<[u8]>>>,
}

/// Light arrays from a chunk or `light_update` packet. Each list has one
/// entry per light section; `Some` replaces what's there.
#[derive(Default, Debug)]
pub struct LightData {
    pub sky: Vec<Option<Box<[u8]>>>,
    pub block: Vec<Option<Box<[u8]>>>,
}

fn read_bitset(r: &mut Reader) -> WireResult<Vec<u64>> {
    let n = r.varint()?;
    if n < 0 || n as usize * 8 > r.remaining() {
        return Err(WireError("bad bit set".into()));
    }
    (0..n).map(|_| r.i64().map(|v| v as u64)).collect()
}

fn bit(set: &[u64], i: usize) -> bool {
    set.get(i / 64).map(|w| w >> (i % 64) & 1 == 1).unwrap_or(false)
}

/// The light part of a chunk or `light_update` packet.
pub fn read_light(r: &mut Reader, light_sections: usize) -> WireResult<LightData> {
    let sky_mask = read_bitset(r)?;
    let block_mask = read_bitset(r)?;
    let empty_sky = read_bitset(r)?;
    let empty_block = read_bitset(r)?;
    let read_arrays = |r: &mut Reader, mask: &[u64], empty: &[u64]| -> WireResult<Vec<Option<Box<[u8]>>>> {
        let n = r.varint()?;
        if n < 0 || n as usize > light_sections + 2 {
            return Err(WireError("bad light count".into()));
        }
        let mut arrays = Vec::with_capacity(n as usize);
        for _ in 0..n {
            arrays.push(r.byte_array()?.to_vec().into_boxed_slice());
        }
        let mut arrays = arrays.into_iter();
        let mut out = vec![None; light_sections];
        for (i, slot) in out.iter_mut().enumerate() {
            if bit(mask, i) {
                *slot = arrays.next().filter(|a| a.len() == 2048);
            } else if bit(empty, i) {
                *slot = Some(vec![0u8; 2048].into_boxed_slice());
            }
        }
        Ok(out)
    };
    let sky = read_arrays(r, &sky_mask, &empty_sky)?;
    let block = read_arrays(r, &block_mask, &empty_block)?;
    Ok(LightData { sky, block })
}

/// A 4-bit light level from an array, at a position inside its section.
#[inline]
fn nibble(a: &[u8], x: i32, y: i32, z: i32) -> u8 {
    let i = (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
    (a[i >> 1] >> ((i & 1) * 4)) & 15
}

pub struct World {
    pub chunks: HashMap<(i32, i32), Chunk>,
    pub min_y: i32,
    pub height: i32,
    /// What's written on signs, by position (four lines).
    pub texts: HashMap<(i32, i32, i32), [String; 4]>,
    /// Banner pattern layers by position (pattern, colour).
    pub banners: HashMap<(i32, i32, i32), Vec<(String, [u8; 3])>>,
}

#[inline]
pub fn section_index(x: usize, y: usize, z: usize) -> usize {
    (y << 8) | (z << 4) | x
}

impl World {
    pub fn new(min_y: i32, height: i32) -> Self {
        World {
            texts: HashMap::new(),
            banners: HashMap::new(),
            chunks: HashMap::new(),
            min_y,
            height,
        }
    }

    pub fn section_count(&self) -> usize {
        (self.height.max(16) / 16) as usize
    }

    /// The block state at a position, or `None` if its chunk isn't loaded.
    /// Above and below the world is air.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<u16> {
        let chunk = self.chunks.get(&(x >> 4, z >> 4))?;
        let rel = y - self.min_y;
        if rel < 0 || rel >= self.height {
            return Some(0);
        }
        let sy = (rel >> 4) as usize;
        Some(match chunk.sections.get(sy).and_then(|s| s.as_ref()) {
            Some(s) => s[section_index((x & 15) as usize, (rel & 15) as usize, (z & 15) as usize)],
            None => 0,
        })
    }

    pub fn light_section_count(&self) -> usize {
        self.section_count() + 2
    }

    /// Sky and block light at a position (0..15).
    pub fn light(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        let Some(chunk) = self.chunks.get(&(x >> 4, z >> 4)) else { return (15, 0) };
        let ls = ((y - self.min_y) >> 4) + 1;
        if ls < 0 {
            return (0, 0);
        }
        let ls = ls as usize;
        if ls >= self.light_section_count() {
            return (15, 0);
        }
        let sky = match chunk.sky.get(ls).and_then(|a| a.as_deref()) {
            Some(a) => nibble(a, x, y - self.min_y, z),
            None => 15,
        };
        let block = match chunk.block_light.get(ls).and_then(|a| a.as_deref()) {
            Some(a) => nibble(a, x, y - self.min_y, z),
            None => 0,
        };
        (sky, block)
    }

    /// Applies new light arrays to a loaded chunk. Returns false if it isn't.
    pub fn apply_light(&mut self, cx: i32, cz: i32, light: LightData) -> bool {
        let n = self.light_section_count();
        let Some(chunk) = self.chunks.get_mut(&(cx, cz)) else { return false };
        chunk.sky.resize(n, None);
        chunk.block_light.resize(n, None);
        for (i, a) in light.sky.into_iter().enumerate().take(n) {
            if a.is_some() {
                chunk.sky[i] = a;
            }
        }
        for (i, a) in light.block.into_iter().enumerate().take(n) {
            if a.is_some() {
                chunk.block_light[i] = a;
            }
        }
        true
    }

    pub fn is_loaded(&self, x: i32, z: i32) -> bool {
        self.chunks.contains_key(&(x >> 4, z >> 4))
    }

    /// Sets a block. Returns false if its chunk isn't loaded.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) -> bool {
        let rel = y - self.min_y;
        if rel < 0 || rel >= self.height {
            return false;
        }
        let count = self.section_count();
        let Some(chunk) = self.chunks.get_mut(&(x >> 4, z >> 4)) else {
            return false;
        };
        let sy = (rel >> 4) as usize;
        if chunk.sections.len() < count {
            chunk.sections.resize_with(count, || None);
        }
        let section = chunk.sections[sy].get_or_insert_with(|| Box::new([0u16; SECTION_VOLUME]));
        section[section_index((x & 15) as usize, (rel & 15) as usize, (z & 15) as usize)] = state;
        true
    }

    pub fn unload(&mut self, cx: i32, cz: i32) -> bool {
        self.chunks.remove(&(cx, cz)).is_some()
    }
}

/// Reads a paletted container (`entries` values). Returns the registry ids,
/// or `None` to skip them (for biomes).
fn read_container(r: &mut Reader, entries: usize, blocks: bool, keep: bool) -> WireResult<Option<Vec<u16>>> {
    let bits = r.u8()? as u32;
    let mut palette: Option<Vec<u32>> = None;
    let storage_bits;
    if bits == 0 {
        palette = Some(vec![r.varint()? as u32]);
        storage_bits = 0;
    } else if (blocks && bits <= 8) || (!blocks && bits <= 3) {
        let len = r.varint()?;
        if !(0..=4096).contains(&len) {
            return Err(WireError("bad palette length".into()));
        }
        let mut p = Vec::with_capacity(len as usize);
        for _ in 0..len {
            p.push(r.varint()? as u32);
        }
        palette = Some(p);
        storage_bits = if blocks { bits.max(4) } else { bits };
    } else {
        // The global palette: values are registry ids, as wide as the wire says.
        storage_bits = bits;
    }
    if storage_bits > 32 {
        return Err(WireError("bad bits per entry".into()));
    }
    let longs = if storage_bits == 0 {
        0
    } else {
        let per = (64 / storage_bits) as usize;
        entries.div_ceil(per)
    };
    if longs * 8 > r.remaining() {
        return Err(WireError("section data is past the end of the packet".into()));
    }
    let mut data = Vec::with_capacity(longs);
    for _ in 0..longs {
        data.push(r.i64()? as u64);
    }
    if !keep {
        return Ok(None);
    }
    let mut out = vec![0u16; entries];
    if storage_bits == 0 {
        let v = palette.as_ref().and_then(|p| p.first().copied()).unwrap_or(0);
        out.iter_mut().for_each(|o| *o = v as u16);
        return Ok(Some(out));
    }
    let per = (64 / storage_bits) as usize;
    let mask = (1u64 << storage_bits) - 1;
    for (i, o) in out.iter_mut().enumerate() {
        let word = data[i / per];
        let id = ((word >> ((i % per) as u32 * storage_bits)) & mask) as u32;
        let v = match &palette {
            Some(p) => p.get(id as usize).copied().unwrap_or(0),
            None => id,
        };
        *o = v.min(u16::MAX as u32) as u16;
    }
    Ok(Some(out))
}

/// Reads the sections of a `level_chunk_with_light` packet's data.
pub fn read_sections(data: &[u8], count: usize) -> WireResult<Vec<Option<Section>>> {
    let mut r = Reader::new(data);
    let mut sections = Vec::with_capacity(count);
    while sections.len() < count && r.remaining() > 0 {
        let non_air = r.i16()?;
        let _fluids = r.i16()?;
        let states = read_container(&mut r, SECTION_VOLUME, true, non_air != 0)?;
        read_container(&mut r, 64, false, false)?;
        sections.push(states.and_then(|v| {
            if v.iter().all(|&s| s == 0) {
                return None;
            }
            let boxed: Box<[u16; SECTION_VOLUME]> = v.into_boxed_slice().try_into().ok()?;
            Some(boxed)
        }));
    }
    sections.resize_with(count, || None);
    Ok(sections)
}

/// A whole `level_chunk_with_light` packet body (after the id): the chunk's
/// position and sections.
/// A chunk packet: position, blocks, and light (None if unreadable).
pub fn read_chunk_packet(r: &mut Reader, section_count: usize) -> WireResult<(i32, i32, Vec<Option<Section>>, Option<LightData>)> {
    read_chunk_packet_with_signs(r, section_count).map(|(x, z, s, l, _, _)| (x, z, s, l))
}

/// What's written on a sign, from its block entity data (four lines).
pub fn sign_lines(tag: &crate::proto::nbt::Tag) -> Option<[String; 4]> {
    let messages = tag.get("front_text")?.get("messages")?.as_list();
    let mut out: [String; 4] = Default::default();
    for (i, m) in messages.iter().take(4).enumerate() {
        out[i] = crate::proto::nbt::component_text(m);
    }
    Some(out)
}

/// A banner's pattern layers, from its block entity data.
pub fn banner_layers(tag: &crate::proto::nbt::Tag) -> Option<Vec<(String, [u8; 3])>> {
    let list = tag.get("patterns")?.as_list();
    let layers: Vec<(String, [u8; 3])> = list
        .iter()
        .filter_map(|l| {
            let pattern = l.get("pattern").and_then(|p| p.as_str().map(String::from).or_else(|| p.get("asset_id").and_then(|a| a.as_str()).map(String::from)))?;
            let colour = l.get("color").and_then(|c| c.as_str()).unwrap_or("white");
            let id = pattern.trim_start_matches("minecraft:").trim_start_matches("banner/").to_string();
            Some((id, super::mesh::dye_colour(colour)))
        })
        .collect();
    (!layers.is_empty()).then_some(layers)
}

/// A chunk packet, and the writing on its signs (block position, lines).
/// Signs and banners found in a chunk packet.
pub type Signs = Vec<((i32, i32, i32), [String; 4])>;
pub type Banners = Vec<((i32, i32, i32), Vec<(String, [u8; 3])>)>;

#[allow(clippy::type_complexity)]
pub fn read_chunk_packet_with_signs(r: &mut Reader, section_count: usize) -> WireResult<(i32, i32, Vec<Option<Section>>, Option<LightData>, Signs, Banners)> {
    let x = r.i32()?;
    let z = r.i32()?;
    let heightmaps = r.varint()?;
    if !(0..=16).contains(&heightmaps) {
        return Err(WireError("bad heightmap count".into()));
    }
    for _ in 0..heightmaps {
        r.varint()?;
        let n = r.varint()?;
        if n < 0 || n as usize * 8 > r.remaining() {
            return Err(WireError("bad heightmap".into()));
        }
        r.bytes(n as usize * 8)?;
    }
    let data = r.byte_array()?;
    let sections = read_sections(data, section_count)?;
    // Block entities (chests, signs…): packed x/z, y, type, data.
    let mut signs = Vec::new();
    let mut banners = Vec::new();
    let light = (|| -> WireResult<LightData> {
        let n = r.varint()?;
        if n < 0 || n as usize > r.remaining() {
            return Err(WireError("bad block entity count".into()));
        }
        for _ in 0..n {
            let xz = r.u8()?;
            let y = r.i16()?;
            r.varint()?;
            let tag = crate::proto::nbt::read_network(r)?;
            let pos = (x * 16 + (xz >> 4) as i32, y as i32, z * 16 + (xz & 15) as i32);
            if let Some(lines) = sign_lines(&tag) {
                signs.push((pos, lines));
            }
            if let Some(layers) = banner_layers(&tag) {
                banners.push((pos, layers));
            }
        }
        read_light(r, section_count + 2)
    })()
    .ok();
    Ok((x, z, sections, light, signs, banners))
}

/// A packed block position (x 26 bits, z 26 bits, y 12 bits).
pub fn unpack_block_pos(packed: i64) -> (i32, i32, i32) {
    ((packed >> 38) as i32, (packed << 52 >> 52) as i32, (packed << 26 >> 38) as i32)
}

/// A packed section position (x 22 bits, z 22 bits, y 20 bits).
pub fn unpack_section_pos(packed: i64) -> (i32, i32, i32) {
    ((packed >> 42) as i32, (packed << 44 >> 44) as i32, (packed << 22 >> 42) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::wire::write_varint;

    fn pack_block(x: i32, y: i32, z: i32) -> i64 {
        (i64::from(x) & 0x3FF_FFFF) << 38 | (i64::from(z) & 0x3FF_FFFF) << 12 | (i64::from(y) & 0xFFF)
    }

    fn pack_section(x: i32, y: i32, z: i32) -> i64 {
        (i64::from(x) & 0x3F_FFFF) << 42 | (i64::from(z) & 0x3F_FFFF) << 20 | (i64::from(y) & 0xF_FFFF)
    }

    #[test]
    fn light_reads_and_looks_up() {
        let mut b = Vec::new();
        // sky mask: section 1 (the world's lowest section); block: none;
        // empty sky: section 2; empty block: none.
        write_varint(&mut b, 1);
        b.extend(2i64.to_be_bytes());
        write_varint(&mut b, 0);
        write_varint(&mut b, 1);
        b.extend(4i64.to_be_bytes());
        write_varint(&mut b, 0);
        write_varint(&mut b, 1);
        write_varint(&mut b, 2048);
        let mut arr = vec![0u8; 2048];
        arr[0] = 0x0F; // x 0, y 0, z 0 → 15; x 1 → 0
        arr[1] = 0x70; // x 3 → 7
        b.extend(&arr);
        write_varint(&mut b, 0);
        let light = read_light(&mut crate::proto::wire::Reader::new(&b), 4).unwrap();
        let mut w = World::new(0, 32);
        w.chunks.insert((0, 0), Chunk { sections: vec![None, None], ..Default::default() });
        assert!(w.apply_light(0, 0, light));
        assert_eq!(w.light(0, 0, 0), (15, 0));
        assert_eq!(w.light(1, 0, 0), (0, 0));
        assert_eq!(w.light(3, 0, 0), (7, 0));
        assert_eq!(w.light(0, 20, 0), (0, 0)); // empty
        assert_eq!(w.light(0, 40, 0), (15, 0)); // above the world
    }

    #[test]
    fn positions_unpack() {
        for &(x, y, z) in &[(0, 0, 0), (-1, -64, -1), (123456, 319, -98765), (-30000000, -2048, 29999999)] {
            assert_eq!(unpack_block_pos(pack_block(x, y, z)), (x, y, z));
        }
        for &(x, y, z) in &[(0, 0, 0), (-1, -4, -1), (7716, 19, -6173)] {
            assert_eq!(unpack_section_pos(pack_section(x, y, z)), (x, y, z));
        }
    }

    /// One section: single-value biomes, and blocks with a 2-entry palette
    /// at 4 bits (the wire minimum for block lists).
    fn section_bytes(fill_first_layer: bool) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(256i16.to_be_bytes());
        b.extend(0i16.to_be_bytes());
        b.push(4);
        write_varint(&mut b, 2);
        write_varint(&mut b, 0); // air
        write_varint(&mut b, 1); // stone
        // 4096 entries, 16 per long.
        for i in 0..256 {
            let word: u64 = if fill_first_layer && i < 16 { 0x1111_1111_1111_1111 } else { 0 };
            b.extend(word.to_be_bytes());
        }
        b.push(0);
        write_varint(&mut b, 5); // biome id
        b
    }

    #[test]
    fn reads_a_section() {
        let data = section_bytes(true);
        let s = read_sections(&data, 1).unwrap();
        let s = s[0].as_ref().unwrap();
        assert_eq!(s[section_index(0, 0, 0)], 1);
        assert_eq!(s[section_index(15, 0, 15)], 1);
        assert_eq!(s[section_index(0, 1, 0)], 0);
    }

    #[test]
    fn world_lookup_and_edit() {
        let mut w = World::new(-64, 384);
        let mut data = section_bytes(true);
        data.extend(section_bytes(false));
        let sections = read_sections(&data, w.section_count()).unwrap();
        assert_eq!(sections.len(), 24);
        w.chunks.insert((-1, 2), Chunk { sections, ..Default::default() });
        assert_eq!(w.block(-16, -64, 32), Some(1));
        assert_eq!(w.block(-1, -64, 47), Some(1));
        assert_eq!(w.block(-1, -63, 47), Some(0));
        assert_eq!(w.block(0, -64, 32), None);
        assert!(w.set_block(-5, 100, 40, 7));
        assert_eq!(w.block(-5, 100, 40), Some(7));
        assert_eq!(w.block(-5, 400, 40), Some(0));
    }

    #[test]
    fn global_palette_and_single_value() {
        // Section with a single value (stone everywhere), then global 15-bit.
        let mut b = Vec::new();
        b.extend(4096i16.to_be_bytes());
        b.extend(0i16.to_be_bytes());
        b.push(0);
        write_varint(&mut b, 1);
        b.push(0);
        write_varint(&mut b, 0);
        let s = read_sections(&b, 1).unwrap();
        assert!(s[0].as_ref().unwrap().iter().all(|&v| v == 1));

        let mut g = Vec::new();
        g.extend(1i16.to_be_bytes());
        g.extend(0i16.to_be_bytes());
        g.push(15);
        let per = 64 / 15; // 4 per long
        for i in 0..4096usize.div_ceil(per) {
            let word: u64 = if i == 0 { 12345 } else { 0 };
            g.extend(word.to_be_bytes());
        }
        g.push(0);
        write_varint(&mut g, 0);
        let s = read_sections(&g, 1).unwrap();
        assert_eq!(s[0].as_ref().unwrap()[0], 12345);
    }
}
