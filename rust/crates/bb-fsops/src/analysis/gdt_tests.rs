use super::*;

const A: &str = "{\r\n\t\"zm_door\" ( \"xmodel.gdf\" )\r\n\t{\r\n\t\t\"filename\" \"door.xmodel_bin\"\r\n\t}\r\n\r\n\t\"zm_door\" ( \"xmodel.gdf\" )\n\t{\n\t\t\"filename\" \"door.xmodel_bin\"\n\t}\n\t\"zm_sign\" ( \"material.gdf\" )\r\n\t{\r\n\t\t\"url\" \"http://x//{y}\"\r\n\t}\r\n}\r\n";

#[test]
fn bb_ops_07_legacy_and_json_assets() {
    let file = Path::new(r"C:\p\a.gdt");
    let assets = gdt_assets(file, A);
    let found: Vec<(&str, &str, usize)> = assets.iter().map(|a| (a.kind.as_str(), a.name.as_str(), a.line)).collect();
    assert_eq!(found, [("xmodel.gdf", "zm_door", 2), ("xmodel.gdf", "zm_door", 7), ("material.gdf", "zm_sign", 11)]);

    let json = "{\n  // a comment\n  \"assets\": [\n    { \"name\": \"fx_a\", \"type\": \"fx\" },\n    { \"name\": \"fx_b\", \"_type\": \"fx\", },\n    { \"name\": \"fx_c\", \"type\": \"\", \"_type\": \"fx\" },\n    { \"name\": \" \", \"type\": \"fx\" },\n  ],\n}\n";
    let assets = gdt_assets(Path::new(r"C:\p\b.gdt"), json);
    let found: Vec<(&str, &str, usize)> = assets.iter().map(|a| (a.kind.as_str(), a.name.as_str(), a.line)).collect();
    assert_eq!(found, [("fx", "fx_a", 4), ("fx", "fx_b", 5)], "an empty `type` doesn't fall through to `_type`");

    // Looks like JSON but has no assets: read as legacy.
    assert!(gdt_assets(file, "{ \"assets\": 3 }").is_empty());
}

#[test]
fn bb_ops_07_duplicate_findings() {
    let mut assets = gdt_assets(Path::new(r"C:\p\b.gdt"), A);
    assets.extend(gdt_assets(
        Path::new(r"C:\p\a.gdt"),
        "\"ZM_DOOR\" ( \"XMODEL.gdf\" )\n{\n}\n\"aaa\" ( \"zz.gdf\" )\n{}\n\"aaa\" ( \"zz.gdf\" )\n{}\n",
    ));
    let found = duplicate_assets(&assets);
    let details: Vec<(&str, usize)> = found.iter().map(|d| (d.detail.as_str(), d.line)).collect();
    assert_eq!(
        details,
        [
            ("xmodel.gdf “zm_door” appears 3 times: b.gdt:2, b.gdt:7, a.gdt:1", 2),
            ("zz.gdf “aaa” appears 2 times: a.gdt:4, a.gdt:6", 4),
        ]
    );
}

#[test]
fn bb_ops_07_cleanup_removes_identical_later_blocks_keeping_line_endings() {
    let file = Path::new(r"C:\p\a.gdt");
    let removals = plan_duplicate_removals(legacy_gdt_blocks(file, A));
    assert_eq!(removals.len(), 1);
    assert_eq!((removals[0].start_line, removals[0].end_line), (7, 10));

    let refs: Vec<&GdtBlock> = removals.iter().collect();
    let (text, removed, skipped) = apply_removals(A, &refs);
    assert_eq!((removed, skipped), (1, 0));
    assert_eq!(
        text.unwrap(),
        "{\r\n\t\"zm_door\" ( \"xmodel.gdf\" )\r\n\t{\r\n\t\t\"filename\" \"door.xmodel_bin\"\r\n\t}\r\n\r\n\t\"zm_sign\" ( \"material.gdf\" )\r\n\t{\r\n\t\t\"url\" \"http://x//{y}\"\r\n\t}\r\n}\r\n"
    );

    // Changed since the analysis: skipped, nothing removed.
    let changed = A.replace("door.xmodel_bin\"\n", "other.xmodel_bin\"\n");
    let (text, removed, skipped) = apply_removals(&changed, &refs);
    assert_eq!((text, removed, skipped), (None, 0, 1));
}

#[test]
fn bb_ops_07_differing_duplicates_are_never_removed() {
    let text = "\"a\" ( \"x.gdf\" )\n{\n\"k\" \"1\"\n}\n\"a\" ( \"x.gdf\" )\n{\n\"k\" \"2\"\n}\n\"a\" ( \"x.gdf\" )\n{\n  \"k\" \"1\"\n}\n";
    let removals = plan_duplicate_removals(legacy_gdt_blocks(Path::new(r"C:\p\a.gdt"), text));
    let lines: Vec<usize> = removals.iter().map(|r| r.start_line).collect();
    assert_eq!(lines, [9], "only the copy identical to the first (ignoring indentation) goes");
}
