//! 构建脚本：从仓库根目录 `MiSans/MiSans/ttf/` 读取 MiSans 静态字重，
//! 规范化后写入 `OUT_DIR`，再由 `src/fonts.rs` 通过 `include_bytes!` 内嵌进可执行文件。
//!
//! 规范化内容（只改写内存副本，不动仓库里的原始字体文件）：
//! 1. `OS/2.usWeightClass` 设为标准字重值（Regular 400 / Medium 500 / Semibold 600 / Bold 700），
//!    让 GPUI 按 NORMAL / MEDIUM / SEMIBOLD / BOLD 请求时能匹配到对应字重的 MiSans；
//! 2. 修正 Windows 平台 name 表记录（nameID 1 家族名 `MiSans`、nameID 2 子家族名与字重一致），
//!    避免 Medium / Semibold 被 DirectWrite 识别成独立字族（`MiSans Medium` 等）；
//! 3. 重新计算改动表的校验和与 `head.checkSumAdjustment`。

use std::env;
use std::fs;
use std::path::PathBuf;

/// 需要内嵌的字重：源文件名后缀 / 规范字重 / 子家族名。
const FONT_WEIGHTS: [(&str, u16, &str); 4] = [
    ("Regular", 400, "Regular"),
    ("Medium", 500, "Medium"),
    ("Semibold", 600, "Semibold"),
    ("Bold", 700, "Bold"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // Windows 资源：将应用图标（ICON 组 ID = 1）编译进 exe，
    // 供资源管理器、任务栏、Alt-Tab 与 GPUI 平台层加载窗口图标使用。
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/app.rc");
        println!("cargo:rerun-if-changed=assets/app.ico");
        embed_resource::compile("assets/app.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap_or_else(|err| panic!("编译 Windows 应用图标资源失败: {err:?}"));
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let font_dir = manifest_dir
        .join("..")
        .join("MiSans")
        .join("MiSans")
        .join("ttf");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    for (file_stem, weight, style_name) in FONT_WEIGHTS {
        let source = font_dir.join(format!("MiSans-{file_stem}.ttf"));
        println!("cargo:rerun-if-changed={}", source.display());
        let data = fs::read(&source)
            .unwrap_or_else(|err| panic!("读取 MiSans 字体失败 {}: {err}", source.display()));
        let patched = normalize_font(data, weight, style_name)
            .unwrap_or_else(|err| panic!("规范化 MiSans 字体失败 {}: {err}", source.display()));
        let target = out_dir.join(format!("MiSans-{file_stem}.ttf"));
        fs::write(&target, patched)
            .unwrap_or_else(|err| panic!("写入内嵌字体失败 {}: {err}", target.display()));
    }
}

#[derive(Clone, Copy)]
struct TableRecord {
    tag: [u8; 4],
    record_offset: usize,
    offset: usize,
    length: usize,
}

fn table_records(data: &[u8]) -> Result<Vec<TableRecord>, String> {
    if data.len() < 12 {
        return Err("文件过短，不是有效的 TTF".into());
    }
    let num_tables = read_u16(data, 4)? as usize;
    let directory_end = 12 + num_tables * 16;
    if directory_end > data.len() {
        return Err("表目录超出文件长度".into());
    }
    let mut records = Vec::with_capacity(num_tables);
    for index in 0..num_tables {
        let record_offset = 12 + index * 16;
        let tag: [u8; 4] = data[record_offset..record_offset + 4]
            .try_into()
            .map_err(|_| "读取表标签失败".to_string())?;
        let offset = read_u32(data, record_offset + 8)? as usize;
        let length = read_u32(data, record_offset + 12)? as usize;
        if offset.checked_add(length).is_none_or(|end| end > data.len()) {
            return Err(format!("表 {:?} 范围非法", String::from_utf8_lossy(&tag)));
        }
        records.push(TableRecord {
            tag,
            record_offset,
            offset,
            length,
        });
    }
    Ok(records)
}

fn normalize_font(mut data: Vec<u8>, weight: u16, style_name: &str) -> Result<Vec<u8>, String> {
    let records = table_records(&data)?;
    let find = |tag: &[u8; 4]| records.iter().copied().find(|record| &record.tag == tag);

    let os2 = find(b"OS/2").ok_or_else(|| "缺少 OS/2 表".to_string())?;
    let head = find(b"head").ok_or_else(|| "缺少 head 表".to_string())?;
    let name = find(b"name").ok_or_else(|| "缺少 name 表".to_string())?;

    // 1) OS/2.usWeightClass（偏移 4，大端 u16）
    data[os2.offset + 4..os2.offset + 6].copy_from_slice(&weight.to_be_bytes());

    // 2) name 表：Windows 平台记录（platformID = 3）的家族名 / 子家族名规范化
    normalize_windows_name_table(&mut data, name, style_name)?;

    // 3) 重算被改动表的校验和（name + OS/2）
    for table in [os2, name] {
        let checksum = table_checksum(&data, table.offset, table.length);
        data[table.record_offset + 4..table.record_offset + 8]
            .copy_from_slice(&checksum.to_be_bytes());
    }

    // 4) head.checkSumAdjustment：先清零，再计算整文件校验和
    let adjustment_offset = head.offset + 8;
    data[adjustment_offset..adjustment_offset + 4].fill(0);
    let whole_checksum = table_checksum(&data, 0, data.len());
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(whole_checksum);
    data[adjustment_offset..adjustment_offset + 4].copy_from_slice(&adjustment.to_be_bytes());

    Ok(data)
}

/// 把 Windows 平台（platformID = 3）name 记录中的 nameID 1（家族名）改成 `MiSans`，
/// nameID 2（子家族名）改成目标字重名；字符串复用 name 表里已有内容，不改变表长度。
fn normalize_windows_name_table(
    data: &mut [u8],
    name: TableRecord,
    style_name: &str,
) -> Result<(), String> {
    let table_end = name.offset + name.length;
    if name.length < 6 {
        return Err("name 表过短".into());
    }
    let count = read_u16(data, name.offset + 2)? as usize;
    let string_storage_offset = name.offset + read_u16(data, name.offset + 4)? as usize;
    let records_start = name.offset + 6;
    if records_start + count * 12 > table_end {
        return Err("name 记录区超出表长度".into());
    }

    let target_utf16: Vec<u8> = style_name
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();

    // 先收集 nameID 17（排版子家族名）在 Windows 平台上的字符串位置，用于复用字符串。
    let mut style_string: Option<(u16, u16, u16)> = None; // (offset, length, languageID)
    for index in 0..count {
        let record = records_start + index * 12;
        let platform_id = read_u16(data, record)?;
        let name_id = read_u16(data, record + 6)?;
        if platform_id == 3 && name_id == 17 {
            let length = read_u16(data, record + 8)?;
            let offset = read_u16(data, record + 10)?;
            style_string = Some((offset, length, read_u16(data, record + 4)?));
            break;
        }
    }
    // 若字体没有 nameID 17，就在原 nameID 2 字符串位置就地写入（要求原长度足够）。
    for index in 0..count {
        let record = records_start + index * 12;
        let platform_id = read_u16(data, record)?;
        let name_id = read_u16(data, record + 6)?;
        if platform_id != 3 {
            continue;
        }
        match name_id {
            // 家族名：写入 "MiSans"（UTF-16BE，12 字节）。
            // 各字重 Windows 家族名均以 "MiSans" 开头，可原地缩短长度。
            1 => {
                let length = read_u16(data, record + 8)? as usize;
                let offset = read_u16(data, record + 10)? as usize;
                let start = string_storage_offset + offset;
                let end = start + length;
                if end > table_end || length < 12 {
                    return Err("nameID 1 字符串范围非法".into());
                }
                let current: Vec<u16> = data[start..start + 12]
                    .chunks_exact(2)
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                    .collect();
                if current != [0x4D, 0x69, 0x53, 0x61, 0x6E, 0x73] {
                    return Err("nameID 1 不以 MiSans 开头".into());
                }
                data[record + 8..record + 10].copy_from_slice(&12u16.to_be_bytes());
            }
            // 子家族名：引用 nameID 17 的字符串（内容即字重名），否则就地写。
            2 => {
                let length = read_u16(data, record + 8)? as usize;
                let offset = read_u16(data, record + 10)? as usize;
                let start = string_storage_offset + offset;
                let end = start + length;
                if end > table_end {
                    return Err("nameID 2 字符串范围非法".into());
                }
                let current: Vec<u8> = data[start..end].to_vec();
                if current == target_utf16 {
                    continue;
                }
                if let Some((style_offset, style_len, _lang)) = style_string {
                    let style_start = string_storage_offset + style_offset as usize;
                    let style_end = style_start + style_len as usize;
                    if style_end <= table_end && data[style_start..style_end] == target_utf16[..] {
                        data[record + 8..record + 10].copy_from_slice(&style_len.to_be_bytes());
                        data[record + 10..record + 12]
                            .copy_from_slice(&style_offset.to_be_bytes());
                        continue;
                    }
                }
                if target_utf16.len() <= length {
                    data[start..start + target_utf16.len()].copy_from_slice(&target_utf16);
                    data[record + 8..record + 10]
                        .copy_from_slice(&(target_utf16.len() as u16).to_be_bytes());
                } else {
                    return Err("nameID 2 长度不足且缺少可复用的 nameID 17 字符串".into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, String> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| "读取 u16 越界".to_string())?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, String> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| "读取 u32 越界".to_string())?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// OpenType 表校验和：按大端 u32 累加，末尾不足 4 字节补 0。
fn table_checksum(data: &[u8], offset: usize, length: usize) -> u32 {
    let mut sum = 0u32;
    let end = offset + length;
    let mut cursor = offset;
    while cursor < end {
        let mut word = [0u8; 4];
        let available = (end - cursor).min(4);
        word[..available].copy_from_slice(&data[cursor..cursor + available]);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
        cursor += 4;
    }
    sum
}