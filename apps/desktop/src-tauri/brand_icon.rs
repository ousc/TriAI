use std::{collections::BTreeMap, fs, path::Path};

type Images = BTreeMap<usize, Vec<u8>>;

fn ico(images: &Images) -> Vec<u8> {
    const SIZES: [usize; 8] = [16, 24, 32, 48, 64, 96, 128, 256];
    let mut file = vec![0, 0, 1, 0];
    file.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16*SIZES.len();
    for size in SIZES {
        let length = images[&size].len();
        // A zero in the byte-sized dimensions means 256 pixels.
        let side = if size == 256 { 0 } else { size as u8 };
        file.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        file.extend_from_slice(&(length as u32).to_le_bytes());
        file.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += length;
    }
    for size in SIZES { file.extend_from_slice(&images[&size]); }
    assert_eq!(file.len(), offset);
    file
}

fn icns(images: &Images) -> Vec<u8> {
    // The same image can serve different logical point sizes at 1x/2x.
    let mut file = b"icns\0\0\0\0".to_vec();
    for (tag, size) in [
        (b"icp4", 16), (b"ic11", 32), (b"icp5", 32), (b"ic12", 64),
        (b"icp6", 64), (b"ic07", 128), (b"ic13", 256), (b"ic08", 256),
        (b"ic14", 512), (b"ic09", 512), (b"ic10", 1024),
    ] {
        let png = &images[&size];
        file.extend_from_slice(tag);
        file.extend_from_slice(&((png.len()+8) as u32).to_be_bytes());
        file.extend_from_slice(png);
    }
    let length = file.len() as u32;
    file[4..8].copy_from_slice(&length.to_be_bytes());
    file
}

fn write(name: &str, bytes: &[u8]) {
    let path = Path::new("generated").join(name);
    assert!(!path.is_symlink(), "图标路径被重定向");
    if fs::read(&path).as_deref().ok() != Some(bytes) {
        fs::write(&path, bytes).expect("无法写入应用图标");
    }
}

pub fn generate() {
    let dir = Path::new("generated");
    assert!(!dir.is_symlink(), "图标目录被重定向");
    fs::create_dir_all(dir).expect("无法创建图标目录");
    let mut images = Images::new();
    println!("cargo:rerun-if-changed=artwork");
    for size in [16,24,32,48,64,96,128,256,512,1024] {
        let bytes = fs::read(format!("artwork/{size}.png")).expect("无法读取应用图标");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        write(&format!("{size}x{size}.png"), &bytes);
        images.insert(size, bytes);
    }
    write("icon.png", &images[&64]);
    write("128x128@2x.png", &images[&256]);
    write("icon.ico", &ico(&images));
    write("icon.icns", &icns(&images));
}
