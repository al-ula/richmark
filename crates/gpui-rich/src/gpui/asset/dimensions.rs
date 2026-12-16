//! Fast header-only dimension probing for encoded image assets.

use super::{
    ImageAssetError, decode_bundled_image_prefix, infer_image_format,
    infer_image_format_from_bytes, resolve_local_file_candidates,
};
use crate::model::inline::ImageAssetId;
use gpui_kit::ImageFormat;
use std::io::Read as _;
use std::path::Path;

/// Intrinsic logical pixel dimensions of an image asset at 100% zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageDimensions {
    pub width: f32,
    pub height: f32,
}

impl ImageDimensions {
    /// Creates validated positive dimensions, returning `None` for non-finite or non-positive sizes.
    pub fn new(width: f32, height: f32) -> Option<Self> {
        (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
            .then_some(Self { width, height })
    }
}

/// Initial prefix size read when probing local files or HTTP responses.
pub const INITIAL_PROBE_BYTES: usize = 64 * 1024;
/// Upper bound on bytes read when retrying a probe for large headers (such as EXIF/ICC profiles).
pub const MAX_PROBE_BYTES: usize = 512 * 1024;

/// Probes intrinsic image dimensions from encoded header bytes without decoding pixels.
pub fn probe_image_dimensions_from_bytes(
    format_hint: Option<ImageFormat>,
    bytes: &[u8],
) -> Option<ImageDimensions> {
    let format = infer_image_format_from_bytes(bytes).or(format_hint)?;
    match format {
        ImageFormat::Png => probe_png(bytes),
        ImageFormat::Jpeg => probe_jpeg(bytes),
        ImageFormat::Gif => probe_gif(bytes),
        ImageFormat::Webp => probe_webp(bytes),
        ImageFormat::Bmp => probe_bmp(bytes),
        ImageFormat::Ico => probe_ico(bytes),
        ImageFormat::Tiff => probe_tiff(bytes),
        ImageFormat::Pnm => probe_pnm(bytes),
        ImageFormat::Svg => probe_svg(bytes),
    }
}

/// Probes intrinsic dimensions for a bundled `data:image/...` URI by decoding only its header prefix.
pub fn probe_bundled_image_dimensions(
    asset_id: &ImageAssetId,
) -> Result<Option<ImageDimensions>, ImageAssetError> {
    let (format, bytes, truncated) = decode_bundled_image_prefix(asset_id, INITIAL_PROBE_BYTES)?;
    if let Some(dimensions) = probe_image_dimensions_from_bytes(Some(format), &bytes) {
        return Ok(Some(dimensions));
    }
    if truncated {
        let (format, bytes, _) = decode_bundled_image_prefix(asset_id, MAX_PROBE_BYTES)?;
        return Ok(probe_image_dimensions_from_bytes(Some(format), &bytes));
    }
    Ok(None)
}

/// Probes intrinsic dimensions for a local image file by reading only its header bytes.
pub(crate) fn probe_local_file_dimensions(
    base_dir: &Path,
    asset_id: &ImageAssetId,
) -> Result<Option<ImageDimensions>, ImageAssetError> {
    let raw_id = asset_id.as_str();
    let candidates = resolve_local_file_candidates(base_dir, raw_id);
    let inferred_from_path = infer_image_format(raw_id);

    let mut last_error: Option<(std::path::PathBuf, std::io::Error)> = None;
    let mut opened: Option<(std::path::PathBuf, std::fs::File)> = None;
    for path in candidates {
        match std::fs::File::open(&path) {
            Ok(file) => {
                opened = Some((path, file));
                break;
            }
            Err(error) => {
                let is_not_found = error.kind() == std::io::ErrorKind::NotFound;
                last_error = Some((path, error));
                if !is_not_found {
                    break;
                }
            }
        }
    }

    let (full_path, mut file) = match opened {
        Some(entry) => entry,
        None => {
            return Err(match last_error {
                Some((_, error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    ImageAssetError::not_found_with_cause(asset_id.clone(), error)
                }
                Some((path, error)) => ImageAssetError::provider_with_cause(
                    asset_id.clone(),
                    format!("failed to open {}", path.display()),
                    error,
                ),
                None => ImageAssetError::not_found(asset_id.clone()),
            });
        }
    };

    let mut buffer = Vec::with_capacity(INITIAL_PROBE_BYTES.min(8192));
    if let Err(error) = read_up_to(&mut file, &mut buffer, INITIAL_PROBE_BYTES) {
        return Err(ImageAssetError::provider_with_cause(
            asset_id.clone(),
            format!("failed to read {}", full_path.display()),
            error,
        ));
    }
    if let Some(dimensions) = probe_image_dimensions_from_bytes(inferred_from_path, &buffer) {
        return Ok(Some(dimensions));
    }

    if buffer.len() >= INITIAL_PROBE_BYTES {
        let remaining = MAX_PROBE_BYTES.saturating_sub(buffer.len());
        if remaining > 0
            && let Err(error) = read_up_to(&mut file, &mut buffer, remaining)
        {
            return Err(ImageAssetError::provider_with_cause(
                asset_id.clone(),
                format!("failed to read {}", full_path.display()),
                error,
            ));
        }
        return Ok(probe_image_dimensions_from_bytes(
            inferred_from_path,
            &buffer,
        ));
    }

    Ok(None)
}

fn read_up_to(
    reader: &mut impl std::io::Read,
    output: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<usize> {
    let before = output.len();
    reader.take(max_bytes as u64).read_to_end(output)?;
    Ok(output.len().saturating_sub(before))
}

fn read_u16_be(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32_le(bytes: &[u8], offset: usize) -> Option<i32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn probe_png(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.get(..8) != Some(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16) != Some(b"IHDR") {
        return None;
    }
    let width = read_u32_be(bytes, 16)?;
    let height = read_u32_be(bytes, 20)?;
    ImageDimensions::new(width as f32, height as f32)
}

fn probe_gif(bytes: &[u8]) -> Option<ImageDimensions> {
    if !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return None;
    }
    let width = read_u16_le(bytes, 6)?;
    let height = read_u16_le(bytes, 8)?;
    ImageDimensions::new(width as f32, height as f32)
}

fn probe_bmp(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.get(..2) != Some(b"BM") {
        return None;
    }
    let header_size = read_u32_le(bytes, 14)?;
    if header_size == 12 {
        let width = read_u16_le(bytes, 18)?;
        let height = read_u16_le(bytes, 20)?;
        return ImageDimensions::new(width as f32, height as f32);
    }
    if header_size >= 40 {
        let width = read_i32_le(bytes, 18)?;
        let height = read_i32_le(bytes, 22)?;
        if width <= 0 || height == 0 {
            return None;
        }
        return ImageDimensions::new(width as f32, height.unsigned_abs() as f32);
    }
    None
}

fn probe_webp(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WEBP") {
        return None;
    }
    match bytes.get(12..16)? {
        b"VP8 " => {
            if bytes.get(23..26) != Some(&[0x9D, 0x01, 0x2A]) {
                return None;
            }
            let width = read_u16_le(bytes, 26)? & 0x3FFF;
            let height = read_u16_le(bytes, 28)? & 0x3FFF;
            ImageDimensions::new(width as f32, height as f32)
        }
        b"VP8L" => {
            if bytes.get(20) != Some(&0x2F) {
                return None;
            }
            let bits = read_u32_le(bytes, 21)?;
            let width = (bits & 0x3FFF) + 1;
            let height = ((bits >> 14) & 0x3FFF) + 1;
            ImageDimensions::new(width as f32, height as f32)
        }
        b"VP8X" => {
            let width_slice = bytes.get(24..27)?;
            let height_slice = bytes.get(27..30)?;
            let width = u32::from_le_bytes([width_slice[0], width_slice[1], width_slice[2], 0]) + 1;
            let height =
                u32::from_le_bytes([height_slice[0], height_slice[1], height_slice[2], 0]) + 1;
            ImageDimensions::new(width as f32, height as f32)
        }
        _ => None,
    }
}

fn probe_jpeg(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.get(..2) != Some(&[0xFF, 0xD8]) {
        return None;
    }
    let mut offset = 2usize;
    while offset < bytes.len() {
        if bytes.get(offset) != Some(&0xFF) {
            return None;
        }
        while bytes.get(offset) == Some(&0xFF) {
            offset += 1;
        }
        let marker = *bytes.get(offset)?;
        offset += 1;
        match marker {
            0xD9 | 0xDA => return None,
            0x00 | 0x01 | 0xD0..=0xD8 => continue,
            _ => {}
        }
        let segment_len = usize::from(read_u16_be(bytes, offset)?);
        if segment_len < 2 {
            return None;
        }
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof {
            let height = read_u16_be(bytes, offset.checked_add(3)?)?;
            let width = read_u16_be(bytes, offset.checked_add(5)?)?;
            return ImageDimensions::new(width as f32, height as f32);
        }
        offset = offset.checked_add(segment_len)?;
    }
    None
}

fn probe_ico(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.get(..4) != Some(&[0x00, 0x00, 0x01, 0x00]) {
        return None;
    }
    let count = usize::from(read_u16_le(bytes, 4)?);
    let mut best: Option<(u32, u32)> = None;
    for index in 0..count {
        let entry_offset = 6usize.checked_add(index.checked_mul(16)?)?;
        let raw_width = *bytes.get(entry_offset)?;
        let raw_height = *bytes.get(entry_offset.checked_add(1)?)?;
        let width = if raw_width == 0 {
            256u32
        } else {
            u32::from(raw_width)
        };
        let height = if raw_height == 0 {
            256u32
        } else {
            u32::from(raw_height)
        };
        let replace = match best {
            None => true,
            Some((best_w, best_h)) => width.saturating_mul(height) > best_w.saturating_mul(best_h),
        };
        if replace {
            best = Some((width, height));
        }
    }
    let (width, height) = best?;
    ImageDimensions::new(width as f32, height as f32)
}

fn probe_tiff(bytes: &[u8]) -> Option<ImageDimensions> {
    let little_endian = match bytes.get(..4)? {
        b"II\x2A\x00" => true,
        b"MM\x00\x2A" => false,
        _ => return None,
    };
    let read_u16 = |offset| {
        if little_endian {
            read_u16_le(bytes, offset)
        } else {
            read_u16_be(bytes, offset)
        }
    };
    let read_u32 = |offset| {
        if little_endian {
            read_u32_le(bytes, offset)
        } else {
            read_u32_be(bytes, offset)
        }
    };

    let ifd_offset = usize::try_from(read_u32(4)?).ok()?;
    let entry_count = usize::from(read_u16(ifd_offset)?);
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;

    for index in 0..entry_count {
        let entry_offset = ifd_offset
            .checked_add(2)?
            .checked_add(index.checked_mul(12)?)?;
        let tag = read_u16(entry_offset)?;
        if tag != 256 && tag != 257 {
            continue;
        }
        let field_type = read_u16(entry_offset.checked_add(2)?)?;
        let value = match field_type {
            3 => u32::from(read_u16(entry_offset.checked_add(8)?)?),
            4 => read_u32(entry_offset.checked_add(8)?)?,
            _ => continue,
        };
        if tag == 256 {
            width = Some(value);
        } else {
            height = Some(value);
        }
        if width.is_some() && height.is_some() {
            break;
        }
    }

    ImageDimensions::new(width? as f32, height? as f32)
}

fn probe_pnm(bytes: &[u8]) -> Option<ImageDimensions> {
    if bytes.len() < 3
        || bytes[0] != b'P'
        || !matches!(bytes[1], b'1'..=b'6')
        || !bytes[2].is_ascii_whitespace()
    {
        return None;
    }
    let mut index = 3usize;
    let mut next_token = || -> Option<u32> {
        loop {
            while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
                index += 1;
            }
            if bytes.get(index) == Some(&b'#') {
                while bytes.get(index).is_some_and(|&byte| byte != b'\n') {
                    index += 1;
                }
                continue;
            }
            break;
        }
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == start {
            return None;
        }
        std::str::from_utf8(bytes.get(start..index)?)
            .ok()?
            .parse::<u32>()
            .ok()
    };
    let width = next_token()?;
    let height = next_token()?;
    ImageDimensions::new(width as f32, height as f32)
}

fn probe_svg(bytes: &[u8]) -> Option<ImageDimensions> {
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let prefix = trimmed.get(..trimmed.len().min(INITIAL_PROBE_BYTES))?;
    let text = match std::str::from_utf8(prefix) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(prefix.get(..error.valid_up_to())?).ok()?,
    };
    let svg_tag = extract_svg_opening_tag(text)?;
    let width = extract_xml_attribute(svg_tag, "width").and_then(parse_svg_length_px);
    let height = extract_xml_attribute(svg_tag, "height").and_then(parse_svg_length_px);
    let view_box = extract_xml_attribute(svg_tag, "viewBox")
        .or_else(|| extract_xml_attribute(svg_tag, "viewbox"))
        .and_then(parse_svg_view_box);

    match (width, height, view_box) {
        (Some(width), Some(height), _) => ImageDimensions::new(width, height),
        (Some(width), None, Some((vb_w, vb_h))) => {
            ImageDimensions::new(width, width * (vb_h / vb_w))
        }
        (None, Some(height), Some((vb_w, vb_h))) => {
            ImageDimensions::new(height * (vb_w / vb_h), height)
        }
        (None, None, Some((vb_w, vb_h))) => ImageDimensions::new(vb_w, vb_h),
        _ => None,
    }
}

fn extract_svg_opening_tag(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(relative) = lower.get(search_from..)?.find("<svg") {
        let start = search_from + relative;
        let after = lower.as_bytes().get(start + 4).copied();
        if matches!(after, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            let rest = text.get(start..)?;
            let mut quote: Option<u8> = None;
            for (index, byte) in rest.bytes().enumerate() {
                match quote {
                    Some(active) if byte == active => quote = None,
                    Some(_) => {}
                    None if byte == b'"' || byte == b'\'' => quote = Some(byte),
                    None if byte == b'>' => return rest.get(..=index),
                    None => {}
                }
            }
            return None;
        }
        search_from = start + 4;
    }
    None
}

fn extract_xml_attribute<'a>(tag: &'a str, target_name: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let mut index = 4usize;
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'>' || bytes[index] == b'/' {
            break;
        }
        let name_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'>'
            && bytes[index] != b'/'
        {
            index += 1;
        }
        let name = tag.get(name_start..index)?;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if bytes.get(index) != Some(&b'=') {
            continue;
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let quote = match bytes.get(index).copied() {
            Some(q @ (b'"' | b'\'')) => {
                index += 1;
                q
            }
            _ => continue,
        };
        let value_start = index;
        while index < bytes.len() && bytes[index] != quote {
            index += 1;
        }
        if bytes.get(index) != Some(&quote) {
            return None;
        }
        let value = tag.get(value_start..index)?;
        index += 1;
        if name.eq_ignore_ascii_case(target_name) {
            return Some(value.trim());
        }
    }
    None
}

fn parse_svg_length_px(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.ends_with('%') {
        return None;
    }
    let split = trimmed
        .find(|ch: char| !(ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-' | 'e' | 'E')))
        .unwrap_or(trimmed.len());
    let number: f32 = trimmed.get(..split)?.parse().ok()?;
    let unit = trimmed.get(split..)?.trim().to_ascii_lowercase();
    let factor = match unit.as_str() {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        _ => return None,
    };
    let px = number * factor;
    (px.is_finite() && px > 0.0).then_some(px)
}

fn parse_svg_view_box(raw: &str) -> Option<(f32, f32)> {
    let mut parts = raw
        .split(|ch: char| ch.is_ascii_whitespace() || ch == ',')
        .filter(|part| !part.is_empty());
    let _min_x: f32 = parts.next()?.parse().ok()?;
    let _min_y: f32 = parts.next()?.parse().ok()?;
    let width: f32 = parts.next()?.parse().ok()?;
    let height: f32 = parts.next()?.parse().ok()?;
    (width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        .then_some((width, height))
}
