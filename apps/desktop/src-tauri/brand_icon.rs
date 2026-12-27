//! triAI's Parnassus seal. Artwork is in a 256-unit square. Each optical
//! size is rendered directly from the curves, never enlarged from a PNG.
use std::{collections::BTreeMap, fs, path::Path};

type Pixel = [u8; 4];
type Point = (f32, f32);
type Paint = fn(f32) -> Pixel;
const NIGHT: Pixel = [9, 18, 41, 255];
const LIGHT: Pixel = [255, 242, 196, 255];

fn mix(a: Pixel, b: Pixel, amount: f32) -> Pixel {
    let t = amount.clamp(0., 1.);
    let channel = |i: usize| (a[i] as f32 * (1. - t) + b[i] as f32 * t + 0.5) as u8;
    [channel(0), channel(1), channel(2), 255]
}

fn gold(y: f32) -> Pixel {
    let honey = [239, 184, 95, 255];
    if y < 104. { mix(honey, LIGHT, (y - 35.) / 69.) }
    else { mix(LIGHT, honey, (y - 104.) / 107.) }
}
fn bronze(y: f32) -> Pixel { mix([244, 186, 97, 255], [166, 91, 33, 255], (y - 43.) / 164.) }
fn shade(_: f32) -> Pixel { NIGHT }
fn shine(_: f32) -> Pixel { LIGHT }
fn amber(y: f32) -> Pixel {
    let middle = [240, 126, 4, 255];
    if y < 170. { mix([255, 224, 91, 255], middle, (y - 138.) / 32.) }
    else { mix(middle, [255, 212, 36, 255], (y - 170.) / 18.) }
}

// Closed cubic contours. Mirror pairs share the exact same scan conversion.
struct Curve(Vec<Point>);
fn at(x: i32, y: i32) -> Curve { Curve(vec![(x as f32, y as f32)]) }
impl Curve {
    fn line(mut self, x: i32, y: i32) -> Self {
        self.0.push((x as f32, y as f32));
        self
    }

    fn c(mut self, x1: i32, y1: i32, x2: i32, y2: i32, x3: i32, y3: i32) -> Self {
        let (x, y) = *self.0.last().unwrap();
        for step in 1..=40 {
            let t = step as f32 / 40.;
            let u = 1. - t;
            let cubic = |p, a: i32, b: i32, end: i32| {
                u*u*u*p + 3.*u*u*t*a as f32 + 3.*u*t*t*b as f32 + t*t*t*end as f32
            };
            self.0.push((cubic(x, x1, x2, x3), cubic(y, y1, y2, y3)));
        }
        self
    }
}

struct Plate {
    n: usize,
    pixels: Vec<Pixel>,
}

impl Plate {
    fn new(n: usize, fine: bool) -> Self {
        let mut pixels = vec![[0; 4]; n*n];
        let unit = 256. / n as f32;
        for y in 0..n {
            let v = (y as f32 + 0.5) * unit;
            let sky = mix([25, 38, 74, 255], [4, 10, 27, 255], v / 243.);
            for x in 0..n {
                let u = (x as f32 + 0.5) * unit;
                let dx = (u - 128.).abs();
                let dy = (v - 128.).abs();
                let a = (dx - 69.).max(0.);
                let b = (dy - 69.).max(0.);
                let edge = 53. - (a*a + b*b).sqrt();
                if edge < 0. { continue; }
                let glow = (1. - (dx*dx + (v-143.)*(v-143.)) / 12700.).max(0.);
                let mut color = mix(sky, [59, 43, 58, 255], glow*glow);
                if fine && edge < 2. {
                    color = mix(color, [98, 121, 161, 255], (1. - edge/2.) * (1. - v/330.));
                }
                if fine && (edge-6.).abs() < 0.62 {
                    color = mix(color, gold(v), 0.21 + 0.35 * dx / 128.);
                }
                pixels[y*n+x] = color;
            }
        }
        Self { n, pixels }
    }

    fn fill(&mut self, outline: Curve, paint: Paint) { self.path(outline, paint, false); }
    fn pair(&mut self, outline: Curve, paint: Paint) { self.path(outline, paint, true); }

    fn path(&mut self, mut outline: Curve, paint: Paint, mirrored: bool) {
        let scale = self.n as f32 / 256.;
        let index = |v: f32| ((v - 0.5).ceil() as usize).min(self.n);
        let mut rows = vec![Vec::<f32>::new(); self.n];
        outline.0.push(outline.0[0]);
        for segment in outline.0.windows(2) {
            let [(x, y), (xx, yy)] = [segment[0], segment[1]];
            let start = index(y.min(yy) * scale);
            let end = index(y.max(yy) * scale);
            if start == end { continue; }
            let slope = (xx-x) / (yy-y);
            for (offset, row) in rows[start..end].iter_mut().enumerate() {
                row.push(x*scale + ((start+offset) as f32 + 0.5 - y*scale)*slope);
            }
        }
        for (y, crossings) in rows.iter_mut().enumerate() {
            if crossings.is_empty() { continue; }
            crossings.sort_unstable_by(f32::total_cmp);
            let color = paint((y as f32 + 0.5)/scale);
            let row = &mut self.pixels[y*self.n..(y+1)*self.n];
            for span in crossings.chunks_exact(2) {
                let (a, b) = (index(span[0]), index(span[1]));
                row[a..b].fill(color);
                if mirrored { row[self.n-b..self.n-a].fill(color); }
            }
        }
    }

    fn disc(&mut self, x: i32, y: i32, r: i32, paint: Paint) {
        let k = (r*552 + 500)/1000;
        self.fill(at(x, y-r).c(x+k,y-r,x+r,y-k,x+r,y).c(x+r,y+k,x+k,y+r,x,y+r)
            .c(x-k,y+r,x-r,y+k,x-r,y).c(x-r,y-k,x-k,y-r,x,y-r), paint);
    }

    fn png(&self, size: usize) -> Vec<u8> {
        assert_eq!(self.n % size, 0);
        let step = self.n / size;
        let count = (step*step) as u32;
        let mut rgba = Vec::with_capacity(size*size*4);
        for y in 0..size {
            for x in 0..size {
                // Premultiplied area sampling keeps transparent corners clean
                // on light and dark desktops. Plate samples are binary alpha.
                let mut sum = [0u32; 3];
                let mut coverage = 0u32;
                for j in y*step..(y+1)*step {
                    let start = j*self.n + x*step;
                    for p in &self.pixels[start..start+step] {
                        if p[3] == 0 { continue; }
                        coverage += 1;
                        for c in 0..3 { sum[c] += p[c] as u32; }
                    }
                }
                for c in sum { rgba.push(((c + coverage/2)/coverage.max(1)) as u8); }
                rgba.push(((coverage*255 + count/2)/count) as u8);
            }
        }
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, size as u32, size as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut output = encoder.write_header().unwrap();
        output.write_image_data(&rgba).unwrap();
        output.finish().unwrap();
        bytes
    }
}

fn spark(x: i32, y: i32, r: i32) -> Curve {
    at(x,y-r).c(x+1,y-2,x+2,y-1,x+r,y).c(x+2,y+1,x+1,y+2,x,y+r)
        .c(x-1,y+2,x-2,y+1,x-r,y).c(x-2,y-1,x-1,y-2,x,y-r)
}

fn portrait(n: usize, fine: bool) -> Plate {
    let mut art = Plate::new(n, fine);
    // A narrow lunar arc behind the eldest sister and two swept wings.
    art.disc(128, 75, 43, gold);
    art.disc(128, 78, 41, shade);
    art.fill(spark(128, 31, 11), shine);
    if fine {
        art.pair(spark(68, 36, 5), gold);
        art.pair(spark(28, 96, 4), shine);
        art.pair(spark(48, 201, 4), gold);
        art.pair(spark(92, 222, 3), gold);
    }
    art.pair(at(32,45).c(59,70,87,65,102,108)
        .c(94,100,86,97,79,95).c(57,89,36,77,32,45), gold);
    art.pair(at(36,74).c(43,84,57,91,69,94).c(56,97,43,94,36,74), bronze);
    art.pair(at(49,65).c(66,78,79,76,96,100).c(80,84,61,84,49,65), shade);
    if fine {
        art.pair(at(40,59).c(50,71,64,80,79,86).c(56,80,47,72,40,59), shade);
        art.pair(at(88,63).c(78,61,72,53,71,48).c(82,51,86,56,88,63), gold);
    }

    // Central veil, neck and folded chiton. The indigo border leaves a
    // distinct gap between the three faces even against the gold wings.
    art.fill(at(91,123).c(109,94,85,48,128,44)
        .c(171,48,147,94,165,123).line(148,158).line(108,158), shade);
    art.disc(128, 50, 11, bronze);
    art.fill(at(99,103).c(107,84,91,49,128,47)
        .c(165,49,149,84,157,103).c(142,93,136,87,128,85)
        .c(120,87,114,93,99,103), bronze);
    art.fill(at(104,97).c(110,78,99,53,128,52)
        .c(157,53,146,78,152,97).c(140,88,115,88,104,97), shade);
    art.fill(at(116,86).c(120,102,109,103,95,111).line(104,151)
        .line(128,124).line(152,151).line(161,111)
        .c(147,103,136,102,140,86).c(133,92,123,92,116,86), gold);
    art.pair(at(97,112).c(113,119,114,125,116,132)
        .c(107,127,104,123,97,123), shade);
    art.pair(at(108,106).c(110,116,121,121,128,122)
        .c(119,116,114,112,108,106), bronze);
    art.fill(at(109,79).c(114,96,125,103,128,103)
        .c(131,103,142,96,147,79), shade);
    art.fill(at(110,71).c(117,68,124,64,128,58)
        .c(132,64,139,68,146,71).c(146,86,135,97,128,98)
        .c(121,97,110,86,110,71), shine);
    art.pair(at(112,76).c(116,79,121,80,125,78)
        .c(122,83,115,82,112,76), shade);
    if fine {
        art.pair(at(113,73).c(117,69,121,71,125,75).c(121,73,117,72,113,73), bronze);
        art.pair(at(103,79).c(101,66,108,51,125,51).c(110,55,106,64,103,79), gold);
        art.fill(at(128,80).line(126,86).line(130,86).line(128,85), bronze);
        art.fill(at(124,90).c(127,89,129,89,132,90).c(130,92,126,92,124,90), bronze);
        art.fill(spark(128, 53, 5), shine);
        art.disc(128, 111, 3, bronze);
    }

    // The two younger sisters face inward. Each profile includes the brow,
    // bridge of the nose, lips and chin in one uninterrupted contour.
    art.pair(at(45,154).c(39,122,41,95,67,91)
        .c(97,86,99,115,103,137).line(102,175).line(60,178), shade);
    art.pair(at(40,157).c(54,137,34,101,66,97)
        .c(82,95,89,105,90,112).c(81,113,67,124,67,140)
        .c(57,156,54,159,40,157), bronze);
    art.pair(at(48,148).c(57,127,45,101,75,102)
        .c(54,107,66,139,48,148), shade);
    art.pair(at(54,164).c(68,152,54,123,76,114)
        .c(79,113,82,109,83,107).c(89,110,91,117,91,121)
        .line(98,130).line(93,132).line(94,135).line(91,136)
        .line(93,138).c(91,145,87,146,79,143)
        .c(76,156,95,161,99,175).line(79,180)
        .c(76,168,68,161,54,164), gold);
    art.pair(at(76,119).c(80,122,84,124,89,123)
        .c(86,127,80,126,76,119), shade);
    art.pair(at(56,155).c(64,145,58,130,71,121)
        .c(66,130,72,143,56,155), shade);
    if fine {
        art.pair(at(80,118).c(83,115,87,115,89,118).c(86,117,84,117,80,118), bronze);
        art.pair(at(48,130).c(47,113,49,102,67,99).c(53,105,51,113,48,130), gold);
        art.pair(spark(67,115,6), shine);
        art.pair(at(69,137).line(73,144).line(70,148).line(67,144), bronze);
    }

    // Wing feathers and drapery form a chalice around the amber drop.
    art.pair(at(22,111).c(40,141,50,160,73,180)
        .c(40,175,23,153,22,111), gold);
    art.pair(at(28,133).c(37,151,48,163,65,174)
        .c(43,167,33,154,28,133), shade);
    art.pair(at(26,159).c(48,181,74,172,95,201)
        .c(60,192,40,193,26,159), bronze);
    art.pair(at(44,183).c(67,201,100,189,122,222)
        .c(94,206,67,219,44,183), gold);
    art.pair(at(58,166).c(84,163,92,193,121,196)
        .c(87,203,76,177,58,166), shine);
    art.pair(at(89,156).c(103,161,103,176,114,187)
        .c(97,182,99,168,89,156), gold);
    if fine {
        art.pair(at(50,191).c(66,201,89,198,106,211)
            .c(85,202,69,208,50,191), shade);
        art.pair(at(35,171).c(48,181,69,180,80,192)
            .c(61,183,44,187,35,171), shade);
    }
    art.fill(spark(128,217,13), gold);
    art.fill(at(128,122).c(126,137,103,151,103,166)
        .c(103,201,153,201,153,166).c(153,151,130,137,128,122), shade);
    art.fill(at(128,129).c(125,140,107,154,107,166)
        .c(107,196,149,196,149,166).c(149,154,131,141,128,129), shine);
    art.fill(at(128,136).c(123,146,110,155,110,166)
        .c(110,191,146,191,146,166).c(146,155,133,146,128,136), amber);
    art.fill(at(125,147).c(116,154,111,165,117,171)
        .c(118,161,121,158,125,147), shine);
    if fine {
        art.fill(at(128,181).c(136,177,140,175,143,166).c(142,176,137,180,128,181), shine);
        art.disc(119,174,2,shine);
    }
    art
}

// At 16–32 px use a solid cameo instead of reducing the engraved details.
fn miniature() -> Plate {
    let mut art = Plate::new(384, false);
    art.fill(at(128,27).c(88,28,95,88,128,95)
        .c(161,88,168,28,128,27), shine);
    art.pair(at(38,40).c(68,53,81,58,97,92)
        .c(58,82,46,73,38,40), gold);
    art.fill(at(91,106).c(105,91,151,91,165,106)
        .line(155,123).line(128,109).line(101,123), gold);
    art.pair(at(37,156).c(47,141,32,101,61,98)
        .c(83,96,85,114,94,128).line(86,131)
        .c(85,143,81,145,74,144).line(77,157)
        .c(61,148,52,152,37,156), shine);
    art.pair(at(24,156).c(45,179,83,170,116,222)
        .c(69,206,39,203,24,156), gold);
    art.fill(at(128,120).c(119,137,99,152,99,169)
        .c(99,206,157,206,157,169).c(157,152,137,137,128,120), amber);
    art.fill(at(129,135).c(118,166,116,150,111,174)
        .c(104,160,120,147,129,135), shine);
    art
}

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
    let mut render = |plate: Plate, sizes: &[usize]| {
        for &size in sizes {
            let bytes = plate.png(size);
            write(&format!("{size}x{size}.png"), &bytes);
            images.insert(size, bytes);
        }
    };
    render(miniature(), &[16, 24, 32]);
    render(portrait(768, false), &[48, 64, 96]);
    render(portrait(2048, true), &[128, 256, 512, 1024]);
    write("icon.png", &images[&64]);
    write("128x128@2x.png", &images[&256]);
    write("icon.ico", &ico(&images));
    write("icon.icns", &icns(&images));
}
