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
