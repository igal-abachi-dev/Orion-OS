//! Build tool: `cargo xtask <command>`.
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::{env, fs};

const HELP: &str = "\
cargo xtask build           compile the loader, kernel and user space
cargo xtask image           build/orion.img: a bootable USB/disk image (runs build)
cargo xtask test            run every host-side test suite
cargo xtask e2e             install, boot and use the system in the test VM
cargo xtask vm [args..]     boot in the bundled Windows Hypervisor test VM
cargo xtask qemu [args..]   boot in QEMU with UEFI firmware
Options for image, vm and qemu:
  --config <file>           use this ORION.CFG (default: ./ORION.CFG if present)";

/// Everything that goes into the boot archive, with the package providing it.
const PROGRAMS: &[(&str, &[&str])] = &[
    ("servers", &["init", "windowd", "fsd", "authd", "netd", "llmd"]),
    ("drivers", &["devmgr", "ps2", "nvme", "ahci", "xhci", "e1000e"]),
    ("apps", &["shell", "assistant", "terminal", "files", "monitor", "settings", "installer"]),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn run(c: &mut Command) {
    let ok = c.status().unwrap_or_else(|e| panic!("cannot run {c:?}: {e}")).success();
    if !ok {
        exit(1);
    }
}

fn cargo_build(target: &str, dir: &str, flags: &[&str], pkgs: &[&str]) -> PathBuf {
    let out = root().join("build").join(dir);
    let mut c = Command::new(env!("CARGO"));
    c.current_dir(root()).args(["build", "--release", "--target", target, "--target-dir"]).arg(&out);
    for p in pkgs {
        c.args(["-p", p]);
    }
    c.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
    run(&mut c);
    out.join(target).join("release")
}

struct Built {
    loader: Vec<u8>,
    kernel: Vec<u8>,
    bootfs: Vec<u8>,
}

/// Drop debug sections: they triple the size of what has to be loaded.
fn strip(elf: Vec<u8>) -> Vec<u8> {
    let e = bootcore::elf::Elf::parse(&elf).expect("not an ELF file");
    let base = elf.as_ptr() as usize;
    let end = e.segments().map(|s| s.data.as_ptr() as usize - base + s.data.len()).max().unwrap_or(0);
    let mut v = elf[..end.max(4096).min(elf.len())].to_vec();
    v[40..48].fill(0); // no section headers any more
    v[58..64].fill(0);
    v
}

/// Rasterise the interface fonts at the sizes in `ui::Face`.
fn fonts() -> Vec<u8> {
    use ui::font::{FaceData, Glyph};
    let load = |n: &str| {
        let b = fs::read(root().join("assets/fonts").join(n)).expect("missing font");
        fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).expect("bad font")
    };
    let (regular, bold) = (load("Inter-Regular.ttf"), load("Inter-SemiBold.ttf"));
    let mono = load("JetBrainsMono-Regular.ttf");
    let ranges = [0x20..=0x7E, 0xA0..=0x17F, 0x2010..=0x2026, 0x2030..=0x203A, 0x2190..=0x2193, 0x2500..=0x259F];
    let more = "•€™−≈≠≤≥✓✗□■▪▶●○◆⌘⏎";
    let text: Vec<char> = ranges.into_iter().flatten().filter_map(char::from_u32).chain(more.chars()).collect();
    let ascii: Vec<char> = (' '..='~').collect();
    let faces = [
        (&regular, 12.0, &text),
        (&regular, 14.0, &text),
        (&bold, 14.0, &text),
        (&bold, 20.0, &text),
        (&bold, 28.0, &ascii),
        (&bold, 72.0, &ascii),
        (&mono, 14.0, &text),
    ];
    let faces: Vec<FaceData> = faces
        .iter()
        .map(|(font, px, chars)| {
            let m = font.horizontal_line_metrics(*px).expect("metrics");
            let have = |c: &char| font.lookup_glyph_index(*c) != 0 || *c == ' ';
            let mut chars: Vec<char> = chars.iter().copied().filter(have).collect();
            chars.sort();
            chars.dedup();
            let glyph = |&ch: &char| {
                let (g, data) = font.rasterize(ch, *px);
                Glyph {
                    ch,
                    x: g.xmin as i16,
                    y: -(g.ymin + g.height as i32) as i16,
                    w: g.width as u16,
                    h: g.height as u16,
                    advance: (g.advance_width * 64.0).round() as u16,
                    data,
                }
            };
            FaceData {
                ascent: m.ascent.round() as u32,
                line: (m.ascent - m.descent + m.line_gap).round() as u32,
                glyphs: chars.iter().map(glyph).collect(),
            }
        })
        .collect();
    ui::font::encode(&faces)
}

fn build() -> Built {
    let r = root();
    let loader = cargo_build("x86_64-unknown-uefi", "boot", &[], &["boot"]);
    let script = |p: &str| format!("link-arg=-T{}", r.join(p).display());
    let common =
        ["-C", "relocation-model=static", "-C", "link-arg=--build-id=none", "-C", "link-arg=-zmax-page-size=4096"];
    // User space is built without SSE (the kernel does not switch that state
    // yet), so the cryptography crates must use their portable code.
    let crypto = [
        "--cfg",
        "aes_backend=\"soft\"",
        "--cfg",
        "polyval_backend=\"soft\"",
        "--cfg",
        "chacha20_backend=\"soft\"",
        "--cfg",
        "poly1305_backend=\"soft\"",
        "--cfg",
        "sha2_backend=\"soft\"",
        "--cfg",
        "curve25519_dalek_backend=\"serial\"",
        "--cfg",
        "getrandom_backend=\"custom\"",
    ];
    let k = script("kernel/kernel.ld");
    let kflags = [&common[..], &["-C", "code-model=kernel", "-C", &k]].concat();
    let kernel = cargo_build("x86_64-unknown-none", "kernel", &kflags, &["kernel"]);
    let u = script("user/user.ld");
    let pkgs: Vec<&str> = PROGRAMS.iter().map(|p| p.0).collect();
    let user = cargo_build("x86_64-unknown-none", "user", &[&common[..], &["-C", &u], &crypto[..]].concat(), &pkgs);

    let read = |p: PathBuf| fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let bins = PROGRAMS.iter().flat_map(|(_, bins)| bins.iter());
    let mut files: Vec<(&str, Vec<u8>)> = bins.map(|b| (*b, strip(read(user.join(b))))).collect();
    files.push(("fonts", fonts()));
    // The installer copies these two onto the target disk.
    let (loader, kernel) = (read(loader.join("bootx64.efi")), strip(read(kernel.join("kernel"))));
    files.push(("loader", loader.clone()));
    files.push(("kernel", kernel.clone()));
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (*n, &d[..])).collect();
    let mut bootfs = vec![0; bootcore::bootfs::image_size(refs.iter().map(|f| f.1.len()))];
    bootcore::bootfs::write(&mut bootfs, &refs).expect("too many programs for the boot archive");
    for (n, d) in &refs {
        println!("  {n:12} {:6} KiB", d.len() / 1024);
    }
    Built { loader, kernel, bootfs }
}

struct Image(Vec<u8>);
impl disk::Dev for Image {
    type Err = ();
    fn sectors(&self) -> u64 {
        (self.0.len() / disk::SECTOR) as u64
    }
    fn read(&mut self, l: u64, b: &mut [u8]) -> Result<(), ()> {
        let a = l as usize * disk::SECTOR;
        b.copy_from_slice(&self.0[a..a + b.len()]);
        Ok(())
    }
    fn write(&mut self, l: u64, b: &[u8]) -> Result<(), ()> {
        let a = l as usize * disk::SECTOR;
        self.0[a..a + b.len()].copy_from_slice(b);
        Ok(())
    }
}

fn image(args: &mut Vec<String>) -> PathBuf {
    let cfg = match args.iter().position(|a| a == "--config") {
        Some(i) if i + 1 < args.len() => {
            args.remove(i);
            fs::read(args.remove(i)).expect("cannot read the config file")
        }
        _ => fs::read(root().join("ORION.CFG")).unwrap_or_default(),
    };
    let b = build();
    let files: Vec<(&str, &[u8])> = vec![
        ("EFI/BOOT/BOOTX64.EFI", &b.loader),
        ("ORION/KERNEL.ELF", &b.kernel),
        ("ORION/BOOTFS.IMG", &b.bootfs),
        ("ORION/ORION.CFG", &cfg),
    ];
    const ESP: u64 = 64 << 11; // 64 MiB in sectors
    let mut img = Image(vec![0; 66 << 20]);
    let part = disk::gpt::Partition {
        kind: disk::gpt::ESP,
        id: *b"OrionLiveImageP1",
        first: 2048,
        last: 2048 + ESP - 1,
        name: "Orion Live".into(),
    };
    disk::gpt::write(&mut img, *b"OrionLiveImage00", &[part]).unwrap();
    let mut p = disk::Part { dev: &mut img, first: 2048, len: ESP };
    disk::fat::format(&mut p, 0x0510_2026, &files).unwrap();
    let out = root().join("build").join("orion.img");
    fs::write(&out, &img.0).expect("cannot write the image");
    println!("{} ({} MiB)", out.display(), img.0.len() >> 20);
    out
}

fn find_qemu() -> Option<PathBuf> {
    let exe = format!("qemu-system-x86_64{}", env::consts::EXE_SUFFIX);
    let mut dirs: Vec<PathBuf> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    dirs.extend([root().join(".tools/qemu"), "C:/Program Files/qemu".into()]);
    dirs.into_iter().map(|d| d.join(&exe)).find(|p| p.is_file())
}

fn qemu(mut args: Vec<String>) {
    let Some(q) = find_qemu() else {
        eprintln!("QEMU not found. Install it (https://www.qemu.org/download) or use `cargo xtask vm`.");
        exit(1);
    };
    let img = image(&mut args);
    let share = q.parent().unwrap().join("share");
    let fw = ["edk2-x86_64-code.fd", "qemu/edk2-x86_64-code.fd"].iter().map(|f| share.join(f));
    let linux =
        ["/usr/share/OVMF/OVMF_CODE.fd", "/usr/share/edk2/x64/OVMF_CODE.fd", "/usr/share/qemu/edk2-x86_64-code.fd"];
    let fw = fw.chain(linux.iter().map(PathBuf::from)).find(|p| p.is_file()).expect("UEFI firmware (OVMF) not found");
    let hdd = root().join("build").join("qemu-disk.img");
    if !hdd.exists() {
        fs::File::create(&hdd).and_then(|f| f.set_len(4 << 30)).expect("cannot create the disk");
    }
    let mut c = Command::new(q);
    c.args(["-machine", "q35", "-m", "2G", "-cpu", "max", "-serial", "stdio", "-vga", "std"]);
    c.args(["-accel", if cfg!(windows) { "whpx" } else { "kvm" }, "-accel", "tcg"]);
    c.arg("-drive").arg(format!("if=pflash,format=raw,unit=0,readonly=on,file={}", fw.display()));
    c.arg("-drive").arg(format!("id=usb,if=none,format=raw,file={}", img.display()));
    c.arg("-drive").arg(format!("id=hdd,if=none,format=raw,file={}", hdd.display()));
    c.args(["-device", "nvme,drive=hdd,serial=orion,bootindex=2"]);
    c.args(["-device", "qemu-xhci", "-device", "usb-storage,drive=usb,bootindex=1", "-device", "usb-tablet"]);
    c.args(["-nic", "user,model=e1000e"]);
    c.args(args);
    run(&mut c);
}

fn vm(mut args: Vec<String>) {
    let img = image(&mut args);
    run(Command::new(env!("CARGO")).current_dir(root()).args(["build", "--quiet", "--release", "-p", "orion-vm"]));
    let exe = root().join("target/release/orion-vm.exe");
    run(Command::new(exe).arg("--usb").arg(img).args(args));
}

/// Run the scripts in tests/e2e, in order, against one virtual disk.
fn e2e() {
    let r = root();
    let cfg = r.join("tests/e2e/mock.cfg");
    let img = image(&mut vec!["--config".into(), cfg.display().to_string()]);
    run(Command::new(env!("CARGO")).current_dir(&r).args(["build", "--quiet", "--release", "-p", "orion-vm"]));
    let disk = r.join("build").join("e2e-disk.img");
    let _ = fs::remove_file(&disk);
    let _ = fs::remove_file(r.join("build/e2e-sata.img"));
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut mock = Command::new(python).arg(r.join("tests/mock_llm.py")).spawn().expect("Python is needed for e2e");
    let mut scripts: Vec<PathBuf> =
        fs::read_dir(r.join("tests/e2e")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "txt")).collect();
    scripts.sort();
    let mut failed = 0;
    for s in scripts {
        let name = s.file_stem().unwrap().to_string_lossy().into_owned();
        println!("=== {name}");
        let mut c = Command::new(r.join("target/release/orion-vm.exe"));
        c.current_dir(&r).arg("--disk").arg(&disk).arg("--script").arg(&s);
        c.arg("--log").arg(r.join("build").join(format!("e2e-{name}.log")));
        // "# config: key = value" needs an installation image of its own.
        let text = fs::read_to_string(&s).expect("script");
        if let Some(extra) = text.lines().find_map(|l| l.strip_prefix("# config: ")) {
            let both = fs::read_to_string(&cfg).unwrap() + extra + "\n";
            let file = r.join("build/e2e-extra.cfg");
            fs::write(&file, both).expect("cannot write the config");
            image(&mut vec!["--config".into(), file.display().to_string()]);
        }
        // A first line such as "# args: --sata" adds options for the VM.
        c.args(text.lines().next().and_then(|l| l.strip_prefix("# args: ")).unwrap_or("").split_whitespace());
        // "live" scripts boot the installation image, the others the disk.
        if name.contains("live") {
            c.arg("--usb").arg(&img);
        }
        let ok = c.status().expect("cannot start the VM").success();
        println!("=== {name}: {}", if ok { "ok" } else { "FAILED" });
        failed += !ok as i32;
    }
    let _ = mock.kill();
    image(&mut vec![]); // leave a normal image behind, not one for the mock
    if failed > 0 {
        println!("{failed} script(s) failed");
        exit(1);
    }
    println!("all end-to-end tests passed");
}

fn test() {
    let mut c = Command::new(env!("CARGO"));
    c.current_dir(root()).args(["test", "--release"]);
    for p in ["kcore", "bootcore", "disk", "ofs", "ui"] {
        c.args(["-p", p]);
    }
    run(&mut c);
}

fn main() {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let cmd = if args.is_empty() { String::new() } else { args.remove(0) };
    match cmd.as_str() {
        "build" => drop(build()),
        "image" => drop(image(&mut args)),
        "test" => test(),
        "e2e" => e2e(),
        "vm" => vm(args),
        "qemu" => qemu(args),
        _ => println!("{HELP}"),
    }
}
