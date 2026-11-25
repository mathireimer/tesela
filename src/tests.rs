use crate::tree;
use crate::view::{self, DrawItems, Settings};

fn settings() -> Settings {
    Settings {
        mapping: crate::colors::Mapping::Folder,
        palette: 0,
        gradient: 0.5,
        draw_items: DrawItems::PackagesAndFiles,
        display_depth: None,
        show_entire_volume: false,
    }
}

#[test]
fn scans_and_draws_a_real_folder() {
    let dir = std::env::temp_dir().join("tesela-prueba");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub/deep")).unwrap();
    std::fs::write(dir.join("a.txt"), vec![1u8; 50_000]).unwrap();
    std::fs::write(dir.join("sub/b.bin"), vec![1u8; 200_000]).unwrap();
    std::fs::write(dir.join("sub/deep/c.bin"), vec![1u8; 10_000]).unwrap();
    let p = tree::Progress::new();
    let t = tree::scan(&dir, false, &p).expect("scan");
    assert!((p.fraction() - 1.0).abs() < 1e-9, "progress ends at {}", p.fraction());
    assert_eq!(p.bytes.load(std::sync::atomic::Ordering::Relaxed), 260_000);
    assert_eq!(t.entries[0].size, 260_000);
    assert_eq!(t.entries[0].num_files, 3);
    let r = view::render(&t, tree::ROOT, &settings(), 200, 100);
    assert_eq!(r.rgba.len(), 200 * 100 * 4);
    let hit = view::hit(&t, tree::ROOT, &settings(), 200.0, 100.0, 10.0, 10.0);
    assert!(hit.is_some());
    // The biggest file sits top-left.
    if let Some((view::Block::Entry(i), _, _)) = hit {
        assert_eq!(t.entries[i as usize].name, "b.bin");
    } else {
        panic!("no file hit");
    }
}

#[test]
fn whole_volume_draws_flat_black_free_space() {
    let t = tree::Tree::demo();
    let mut s = settings();
    s.show_entire_volume = true;
    let r = view::render(&t, tree::ROOT, &s, 300, 200);
    let black = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[0] == 0 && p[1] == 0 && p[2] == 0).count();
    let grey = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[0] == 85 && p[1] == 85 && p[2] == 85).count();
    // Free space is 1/3 of the demo volume, used-but-not-scanned another third.
    assert!(black > 300 * 200 / 4, "black pixels: {}", black);
    assert!(grey > 300 * 200 / 4, "dark grey pixels: {}", grey);
}

#[test]
fn balance_keeps_total() {
    let t = tree::Tree::demo();
    let e = &t.entries[0];
    let f = e.files.as_ref().map(|n| n.size(&t.entries)).unwrap_or(0);
    let d = e.dirs.as_ref().map(|n| n.size(&t.entries)).unwrap_or(0);
    assert_eq!(f + d, e.size);
}

#[test]
fn largest_files_are_sorted_and_limited() {
    let t = tree::Tree::demo();
    let top = t.largest_files(tree::ROOT, 50);
    assert_eq!(top.len(), 50);
    for w in top.windows(2) {
        assert!(t.entries[w[0] as usize].size >= t.entries[w[1] as usize].size);
    }
    let biggest = t.entries.iter().filter(|e| !e.is_dir).map(|e| e.size).max().unwrap();
    assert_eq!(t.entries[top[0] as usize].size, biggest);
}
