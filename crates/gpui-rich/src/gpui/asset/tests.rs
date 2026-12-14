use super::*;

#[test]
fn unavailable_image_classification_handles_failed_loading_and_provider_presence() {
    let linked = ImageAssetId::new("missing.png").expect("linked asset id");
    let bundled = ImageAssetId::new("data:image/png;base64,AAAA").expect("bundled asset id");
    let mut cache = HashMap::new();

    assert!(is_image_unavailable(&linked, &cache, false));
    assert!(!is_image_unavailable(&linked, &cache, true));
    assert!(!is_image_unavailable(&bundled, &cache, false));

    cache.insert(linked.clone(), LoadedAsset::Loading);
    assert!(!is_image_unavailable(&linked, &cache, true));

    cache.insert(
        linked.clone(),
        LoadedAsset::Failed(ImageAssetError::not_found(linked.clone())),
    );
    assert!(is_image_unavailable(&linked, &cache, true));

    cache.insert(
        bundled.clone(),
        LoadedAsset::Failed(ImageAssetError::decode(bundled.clone(), "invalid")),
    );
    assert!(is_image_unavailable(&bundled, &cache, false));
}

#[test]
fn infer_image_format_handles_queries_fragments_and_magic_bytes() {
    assert_eq!(
        infer_image_format("https://example.com/photo.png?w=400#top"),
        Some(ImageFormat::Png)
    );
    assert_eq!(
        infer_image_format("assets/icon.svg#badge"),
        Some(ImageFormat::Svg)
    );
    assert_eq!(
        infer_image_format_from_media_type("image/webp; charset=binary"),
        Some(ImageFormat::Webp)
    );
    assert_eq!(
        infer_image_format_from_bytes(b"\x89PNG\r\n\x1a\nrest"),
        Some(ImageFormat::Png)
    );
    assert_eq!(
        infer_image_format_from_bytes(b"RIFF\x00\x00\x00\x00WEBPvp8 "),
        Some(ImageFormat::Webp)
    );
    assert_eq!(
        infer_image_format_from_bytes(
            b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"
        ),
        Some(ImageFormat::Svg)
    );
}

#[test]
fn decode_bundled_image_accepts_whitespace_base64_and_percent_encoded_svg() {
    let wrapped =
        ImageAssetId::new("data:image/png;base64,iVBORw0KGgo=\n").expect("wrapped data uri");
    let decoded = decode_bundled_image(&wrapped).expect("decode wrapped base64");
    assert!(matches!(
        decoded,
        ImageAssetData::Encoded {
            format: ImageFormat::Png,
            ..
        }
    ));

    let svg = ImageAssetId::new(
        "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%3C%2Fsvg%3E",
    )
    .expect("svg data uri");
    let decoded_svg = decode_bundled_image(&svg).expect("decode percent-encoded svg");
    match decoded_svg {
        ImageAssetData::Encoded { format, bytes } => {
            assert_eq!(format, ImageFormat::Svg);
            assert_eq!(
                String::from_utf8(bytes).expect("utf8 svg"),
                "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"
            );
        }
        ImageAssetData::Decoded(_) => panic!("expected encoded svg payload"),
    }
}

#[test]
fn resolve_local_file_candidates_decodes_file_uris_and_percent_encoding() {
    let base = Path::new("/docs");
    let candidates = resolve_local_file_candidates(base, "images/my%20photo.png?v=1");
    assert_eq!(
        candidates,
        vec![
            PathBuf::from("/docs/images/my photo.png"),
            PathBuf::from("/docs/images/my%20photo.png"),
        ]
    );

    let file_uri_candidates =
        resolve_local_file_candidates(base, "file://localhost/tmp/test%20icon.svg#hero");
    assert_eq!(
        file_uri_candidates,
        vec![
            PathBuf::from("/tmp/test icon.svg"),
            PathBuf::from("/tmp/test%20icon.svg"),
        ]
    );
}

#[test]
fn probe_image_dimensions_parses_raster_and_svg_headers_without_decoding() {
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&640u32.to_be_bytes());
    png.extend_from_slice(&480u32.to_be_bytes());
    assert_eq!(
        probe_image_dimensions_from_bytes(None, &png),
        Some(ImageDimensions {
            width: 640.0,
            height: 480.0
        })
    );

    // JPEG with APP0 segment before SOF0.
    let jpeg: &[u8] = &[
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x06, 0x4A, 0x46, 0x49, 0x46, 0xFF, 0xC0, 0x00, 0x0B, 0x08,
        0x01, 0x90, // height = 400
        0x03, 0x20, // width = 800
        0x01, 0x01, 0x11, 0x00,
    ];
    assert_eq!(
        probe_image_dimensions_from_bytes(None, jpeg),
        Some(ImageDimensions {
            width: 800.0,
            height: 400.0
        })
    );

    let gif = b"GIF89a\x40\x01\xf0\x00";
    assert_eq!(
        probe_image_dimensions_from_bytes(None, gif),
        Some(ImageDimensions {
            width: 320.0,
            height: 240.0
        })
    );

    // WebP VP8X: 500x250 (stored as width-1, height-1 in 24-bit LE).
    let mut webp = vec![0u8; 30];
    webp[..4].copy_from_slice(b"RIFF");
    webp[8..16].copy_from_slice(b"WEBPVP8X");
    let width_m1 = 499u32.to_le_bytes();
    let height_m1 = 249u32.to_le_bytes();
    webp[24..27].copy_from_slice(&width_m1[..3]);
    webp[27..30].copy_from_slice(&height_m1[..3]);
    assert_eq!(
        probe_image_dimensions_from_bytes(None, &webp),
        Some(ImageDimensions {
            width: 500.0,
            height: 250.0
        })
    );

    // SVG with viewBox and width in pt (150pt = 200px, aspect 2:1 -> height = 100px).
    let svg =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="150pt" viewBox="0 0 400 200"></svg>"#;
    assert_eq!(
        probe_image_dimensions_from_bytes(None, svg),
        Some(ImageDimensions {
            width: 200.0,
            height: 100.0
        })
    );

    // Bundled 2x1 PNG data URI.
    let bundled = ImageAssetId::new(concat!(
        "data:image/png;base64,",
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGO4ppLC0fAEAAlLAsu5bKHnAAAAAElFTkSuQmCC"
    ))
    .expect("bundled png id");
    assert_eq!(
        probe_bundled_image_dimensions(&bundled).expect("probe bundled"),
        Some(ImageDimensions {
            width: 2.0,
            height: 1.0
        })
    );
}
