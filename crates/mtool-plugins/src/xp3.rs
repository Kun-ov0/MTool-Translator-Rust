//! 最小标准 XP3 解包/打包后端（移植自 `plugins/MTool_GameLocalization_EXE_clean/xp3_adapter.py`）。
//! 支持常见未加密 XP3：zlib 压缩索引 + zlib 压缩条目；检测加密档并拒绝修改。

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const SIG: &[u8] = b"XP3\x0d\x0a \x0a\x1a\x8bg\x01";
pub const ENCRYPTED_FLAG: u32 = 0x8000_0000;
pub const MAX_UNCOMPRESSED: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Xp3Entry {
    pub name: String,
    pub data_offset: u64,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub compressed: bool,
    pub adler: u32,
    pub encrypted: bool,
    pub flags: u32,
}

#[derive(Debug)]
pub struct Xp3Archive {
    pub path: PathBuf,
    pub entries: Vec<Xp3Entry>,
}

impl Xp3Archive {
    pub fn open(path: &Path) -> Result<Self, String> {
        let data = fs::read(path).map_err(|e| format!("读取 XP3 失败: {e}"))?;
        if !data.starts_with(SIG) {
            return Err("不是标准 XP3 文件".into());
        }
        if data.len() < SIG.len() + 8 {
            return Err("XP3 头损坏".into());
        }
        let off = u64::from_le_bytes(data[SIG.len()..SIG.len() + 8].try_into().unwrap()) as usize;
        if off >= data.len() {
            return Err("XP3 索引损坏".into());
        }
        let flag = data[off];
        let index: Vec<u8>;
        if flag == 0 {
            if off + 9 > data.len() {
                return Err("XP3 索引损坏".into());
            }
            let size = u64::from_le_bytes(data[off + 1..off + 9].try_into().unwrap());
            if size > MAX_UNCOMPRESSED {
                return Err("索引尺寸超限（疑似解压炸弹）".into());
            }
            let start = off + 9;
            let end = start + size as usize;
            if end > data.len() {
                return Err("XP3 索引不完整".into());
            }
            index = data[start..end].to_vec();
        } else if flag & 1 != 0 {
            if off + 17 > data.len() {
                return Err("XP3 索引损坏".into());
            }
            let csize = u64::from_le_bytes(data[off + 1..off + 9].try_into().unwrap()) as usize;
            let usize_ = u64::from_le_bytes(data[off + 9..off + 17].try_into().unwrap());
            if usize_ > MAX_UNCOMPRESSED {
                return Err("索引解压后尺寸超限（疑似解压炸弹）".into());
            }
            let start = off + 17;
            if start + csize > data.len() {
                return Err("XP3 索引不完整".into());
            }
            index = zlib_decompress(&data[start..start + csize]).map_err(|e| format!("XP3 索引解压失败: {e}"))?;
            if index.len() as u64 != usize_ {
                return Err("索引解压长度不匹配".into());
            }
        } else {
            return Err(format!("未知 XP3 索引标志 0x{flag:02x}"));
        }
        let entries = parse_index(&index)?;
        Ok(Self { path: path.to_path_buf(), entries })
    }

    pub fn encrypted(&self) -> bool {
        self.entries.iter().any(|e| e.encrypted)
    }

    pub fn extract_to(&self, out_dir: &Path) -> Result<usize, String> {
        if self.encrypted() {
            return Err("检测到加密 XP3；内置后端暂不修改加密档，需使用对应外部解包器/补丁方案".into());
        }
        let data = fs::read(&self.path).map_err(|e| format!("读取 XP3 失败: {e}"))?;
        fs::create_dir_all(out_dir).map_err(|e| format!("创建输出目录失败: {e}"))?;
        let out_abs = fs::canonicalize(out_dir).unwrap_or_else(|_| out_dir.to_path_buf());
        for e in &self.entries {
            let normalized = e.name.replace('\\', "/");
            let parts: Vec<&str> = normalized.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
            if parts.is_empty() || parts.iter().any(|p| *p == ".." || p.contains(':')) {
                return Err(format!("{}: 档名含非法路径段，拒绝解包", e.name));
            }
            if e.uncompressed_size > MAX_UNCOMPRESSED {
                return Err(format!("{}: 声明解压尺寸超限（疑似解压炸弹）", e.name));
            }
            let start = e.data_offset as usize;
            let end = start.saturating_add(e.compressed_size as usize);
            if end > data.len() {
                return Err(format!("{}: 条目数据损坏（越界）", e.name));
            }
            let blob = &data[start..end];
            let out_data = if e.compressed {
                zlib_decompress(blob).map_err(|er| format!("{}: 条目数据损坏: {er}", e.name))?
            } else {
                blob.to_vec()
            };
            if out_data.len() as u64 != e.uncompressed_size {
                return Err(format!("{}: 长度不匹配", e.name));
            }
            if e.adler != 0 && adler32(&out_data) != e.adler {
                return Err(format!("{}: Adler32 校验失败", e.name));
            }
            let mut dst = out_abs.clone();
            for p in &parts {
                dst.push(p);
            }
            let dst_canon_parent = dst.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| out_abs.clone());
            if !dst_canon_parent.starts_with(&out_abs) {
                return Err(format!("{}: 解包路径越出输出目录，拒绝写入", e.name));
            }
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|er| format!("创建目录失败: {er}"))?;
            }
            fs::write(&dst, &out_data).map_err(|er| format!("写入 {} 失败: {er}", dst.display()))?;
        }
        Ok(self.entries.len())
    }
}

fn zlib_decompress(blob: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = ZlibDecoder::new(blob);
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = dec.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() as u64 > MAX_UNCOMPRESSED {
            return Err("解压尺寸超限".into());
        }
    }
    Ok(out)
}

fn zlib_compress(raw: &[u8], level: u32) -> Result<Vec<u8>, String> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::new(level));
    enc.write_all(raw).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

pub fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

fn read_chunks(buf: &[u8]) -> Result<Vec<([u8; 4], &[u8])>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 12 <= buf.len() {
        let tag: [u8; 4] = buf[pos..pos + 4].try_into().unwrap();
        let size = u64::from_le_bytes(buf[pos + 4..pos + 12].try_into().unwrap()) as usize;
        pos += 12;
        if pos + size > buf.len() {
            return Err("索引 chunk 越界".into());
        }
        out.push((tag, &buf[pos..pos + size]));
        pos += size;
    }
    Ok(out)
}

fn parse_index(index: &[u8]) -> Result<Vec<Xp3Entry>, String> {
    let mut entries = Vec::new();
    for (tag, data) in read_chunks(index)? {
        if &tag != b"File" {
            continue;
        }
        let mut name: Option<String> = None;
        let mut info_flags = 0u32;
        let mut arc = 0u64;
        let mut org = 0u64;
        let mut off: Option<u64> = None;
        let mut seg_arc = 0u64;
        let mut seg_org = 0u64;
        let mut compressed = false;
        let mut adler = 0u32;
        for (stag, sdata) in read_chunks(data)? {
            match &stag {
                b"info" if sdata.len() >= 22 => {
                    info_flags = u32::from_le_bytes(sdata[0..4].try_into().unwrap());
                    org = u64::from_le_bytes(sdata[4..12].try_into().unwrap());
                    arc = u64::from_le_bytes(sdata[12..20].try_into().unwrap());
                    let nl = u16::from_le_bytes(sdata[20..22].try_into().unwrap()) as usize;
                    let raw_end = (22 + nl * 2).min(sdata.len());
                    let units: Vec<u16> = sdata[22..raw_end]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    name = Some(String::from_utf16_lossy(&units));
                }
                b"segm" if sdata.len() >= 28 => {
                    let flags = u32::from_le_bytes(sdata[0..4].try_into().unwrap());
                    off = Some(u64::from_le_bytes(sdata[4..12].try_into().unwrap()));
                    seg_arc = u64::from_le_bytes(sdata[12..20].try_into().unwrap());
                    seg_org = u64::from_le_bytes(sdata[20..28].try_into().unwrap());
                    compressed = flags & 1 != 0;
                }
                b"adlr" if sdata.len() >= 4 => {
                    adler = u32::from_le_bytes(sdata[0..4].try_into().unwrap());
                }
                _ => {}
            }
        }
        let Some(name) = name else { continue };
        let Some(off) = off else { continue };
        if name.is_empty() {
            continue;
        }
        entries.push(Xp3Entry {
            name,
            data_offset: off,
            compressed_size: if seg_arc != 0 { seg_arc } else { arc },
            uncompressed_size: if seg_org != 0 { seg_org } else { org },
            compressed,
            adler,
            encrypted: info_flags & ENCRYPTED_FLAG != 0,
            flags: info_flags,
        });
    }
    Ok(entries)
}

/// 将目录打包为标准 XP3，返回条目数。
pub fn pack_dir(src_dir: &Path, out_path: &Path, compress_level: u32) -> Result<usize, String> {
    let src_abs = fs::canonicalize(src_dir).map_err(|e| format!("源目录无效: {e}"))?;
    let out_abs = fs::canonicalize(out_path.parent().unwrap_or(Path::new(".")))
        .map(|p| p.join(out_path.file_name().unwrap_or_default()))
        .unwrap_or_else(|_| out_path.to_path_buf());
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    fn rec(root: &Path, dir: &Path, out_abs: &Path, files: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                rec(root, &p, out_abs, files);
            } else if p != *out_abs {
                if let Ok(rel) = p.strip_prefix(root) {
                    files.push((rel.to_string_lossy().replace('\\', "/"), p));
                }
            }
        }
    }
    rec(&src_abs, &src_abs, &out_abs, &mut files);
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    let mut out = fs::File::create(out_path).map_err(|e| format!("创建 XP3 失败: {e}"))?;
    out.write_all(SIG).map_err(|e| e.to_string())?;
    out.write_all(&0u64.to_le_bytes()).map_err(|e| e.to_string())?;
    struct Rec {
        name: String,
        off: u64,
        csize: u64,
        usize: u64,
        cflag: u32,
        adler: u32,
    }
    let mut recs = Vec::new();
    for (name, path) in files {
        let raw = fs::read(&path).map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
        let ad = adler32(&raw);
        let packed = zlib_compress(&raw, compress_level)?;
        let (data, cflag) = if packed.len() < raw.len() { (packed, 1u32) } else { (raw.clone(), 0u32) };
        let off = out.stream_position().map_err(|e| e.to_string())?;
        out.write_all(&data).map_err(|e| e.to_string())?;
        recs.push(Rec { name, off, csize: data.len() as u64, usize: raw.len() as u64, cflag, adler: ad });
    }
    let mut idx: Vec<u8> = Vec::new();
    for r in &recs {
        let units: Vec<u16> = r.name.encode_utf16().collect();
        let mut info = Vec::new();
        info.extend_from_slice(&0u32.to_le_bytes());
        info.extend_from_slice(&r.usize.to_le_bytes());
        info.extend_from_slice(&r.csize.to_le_bytes());
        info.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in &units {
            info.extend_from_slice(&u.to_le_bytes());
        }
        let mut seg = Vec::new();
        seg.extend_from_slice(&r.cflag.to_le_bytes());
        seg.extend_from_slice(&r.off.to_le_bytes());
        seg.extend_from_slice(&r.csize.to_le_bytes());
        seg.extend_from_slice(&r.usize.to_le_bytes());
        let mut ad = Vec::new();
        ad.extend_from_slice(&r.adler.to_le_bytes());
        let mut fd = Vec::new();
        fd.extend_from_slice(b"info");
        fd.extend_from_slice(&(info.len() as u64).to_le_bytes());
        fd.extend_from_slice(&info);
        fd.extend_from_slice(b"segm");
        fd.extend_from_slice(&(seg.len() as u64).to_le_bytes());
        fd.extend_from_slice(&seg);
        fd.extend_from_slice(b"adlr");
        fd.extend_from_slice(&(ad.len() as u64).to_le_bytes());
        fd.extend_from_slice(&ad);
        idx.extend_from_slice(b"File");
        idx.extend_from_slice(&(fd.len() as u64).to_le_bytes());
        idx.extend_from_slice(&fd);
    }
    let packed_idx = zlib_compress(&idx, 9)?;
    let idx_off = out.stream_position().map_err(|e| e.to_string())?;
    out.write_all(&[1u8]).map_err(|e| e.to_string())?;
    out.write_all(&(packed_idx.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&(idx.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    out.write_all(&packed_idx).map_err(|e| e.to_string())?;
    use std::io::{Seek, SeekFrom};
    out.seek(SeekFrom::Start(SIG.len() as u64)).map_err(|e| e.to_string())?;
    out.write_all(&idx_off.to_le_bytes()).map_err(|e| e.to_string())?;
    Ok(recs.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_and_extract_roundtrip() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("mtool-xp3-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "こんにちは、世界！".repeat(20)).unwrap();
        fs::write(src.join("sub").join("b.bin"), [0u8, 1, 2, 3, 4, 5]).unwrap();
        let archive = base.join("pack.xp3");
        let n = pack_dir(&src, &archive, 9).unwrap();
        assert_eq!(n, 2);
        let arc = Xp3Archive::open(&archive).unwrap();
        assert_eq!(arc.entries.len(), 2);
        assert!(!arc.encrypted());
        let out = base.join("out");
        assert_eq!(arc.extract_to(&out).unwrap(), 2);
        assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "こんにちは、世界！".repeat(20));
        assert_eq!(fs::read(out.join("sub/b.bin")).unwrap(), vec![0, 1, 2, 3, 4, 5]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn adler_check() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E60398);
    }
}