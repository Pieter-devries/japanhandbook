use std::collections::HashSet;
use std::sync::OnceLock;

use crate::citations::validate_citations_slice;
use crate::content::read_content_dir_json;
use crate::models::GuideSeed;

fn cached_kanto_guides() -> &'static [GuideSeed] {
    static GUIDES: OnceLock<Vec<GuideSeed>> = OnceLock::new();
    GUIDES.get_or_init(|| {
        let entries = read_content_dir_json("guides")
            .unwrap_or_else(|e| panic!("Failed to load guides from CONTENT_DIR: {e}"));
        assert!(
            !entries.is_empty(),
            "No guide JSON files found under CONTENT_DIR/guides"
        );
        let mut seen_slugs = HashSet::with_capacity(entries.len());
        entries
            .into_iter()
            .map(|(path, raw)| {
                let guide = serde_json::from_str::<GuideSeed>(&raw)
                    .unwrap_or_else(|e| panic!("Invalid guide JSON {path}: {e}"));
                assert!(
                    seen_slugs.insert(guide.slug.clone()),
                    "Duplicate guide slug '{}' in {path}",
                    guide.slug
                );
                validate_citations_slice(&guide.citations)
                    .unwrap_or_else(|e| panic!("Invalid citations in guide {path}: {e}"));
                guide
            })
            .collect()
    })
}

pub fn all_kanto_guides() -> Vec<GuideSeed> {
    cached_kanto_guides().to_vec()
}
