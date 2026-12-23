//! Stands in for link.exe: links as asked; then, for the test program and with LINKN_DIR set, LINKN times more from
//! the same objects in another order each time: the same machine code in other places.
use std::{env, fs, path::PathBuf, process::{Command, exit}};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let link = env::split_paths(&env::var_os("PATH").unwrap())
        .map(|p| p.join("link.exe"))
        .find(|p| p.to_string_lossy().contains("Microsoft Visual Studio") && p.is_file())
        .expect("link.exe");
    let done = Command::new(&link).args(&args).status().expect("link.exe runs");
    if !done.success() {
        exit(done.code().unwrap_or(1));
    }
    let Some(dir) = env::var_os("LINKN_DIR").map(PathBuf::from) else { return };
    let mut all = Vec::new();
    for a in &args {
        let Some(file) = a.strip_prefix('@') else { all.push(a.clone()); continue };
        let bytes = fs::read(file).unwrap();
        let text = if bytes.starts_with(&[0xff, 0xfe]) {
            String::from_utf16(&bytes[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()).unwrap()
        } else {
            String::from_utf8(bytes).unwrap()
        };
        all.extend(text.lines().map(|l| l.trim().trim_matches('"').to_owned()).filter(|l| !l.is_empty()));
    }
    let Some(out) = all.iter().position(|a| a.starts_with("/OUT:") && a.contains("larp_gpu-") && a.ends_with(".exe")) else { return };
    let objects: Vec<usize> = (0..all.len()).filter(|&i| all[i].ends_with(".rcgu.o")).collect();
    println!("linkn: {} objects", objects.len());
    fs::create_dir_all(&dir).unwrap();
    for n in 1..=env::var("LINKN").unwrap().parse::<u64>().unwrap() {
        let (mut args, mut order) = (all.clone(), objects.clone());
        let mut seed = n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        for i in (1..order.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            order.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        for (&to, &from) in objects.iter().zip(&order) {
            args[to] = all[from].clone();
        }
        args[out] = format!("/OUT:{}", dir.join(format!("{n}.exe")).display());
        let text: String = args.iter().map(|a| format!("\"{a}\"\n")).collect();
        let file = dir.join("args.txt");
        let bytes: Vec<u8> = std::iter::once(0xfeff).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        fs::write(&file, bytes).unwrap();
        let done = Command::new(&link).arg(format!("@{}", file.display())).status().expect("link.exe runs");
        if !done.success() {
            exit(done.code().unwrap_or(1));
        }
    }
}
