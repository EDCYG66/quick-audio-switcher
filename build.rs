use std::env;
use std::fs;
use std::path::PathBuf;

/// Pure-Rust, zero-dependency Windows PE/COFF `.rsrc` icon resource emitter.
/// Compiles `assets/app.ico` into `RT_ICON` (3) and `RT_GROUP_ICON` (14, ID 1)
/// inside a standard COFF object file linked natively by both MinGW `ld` and MSVC `link.exe`.
fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let (machine, reloc_type): (u16, u16) = match arch.as_str() {
        "x86_64" => (0x8664, 3), // IMAGE_FILE_MACHINE_AMD64, IMAGE_REL_AMD64_ADDR32NB
        "x86" => (0x014C, 7),    // IMAGE_FILE_MACHINE_I386, IMAGE_REL_I386_DIR32NB
        "aarch64" => (0xAA64, 2), // IMAGE_FILE_MACHINE_ARM64, IMAGE_REL_ARM64_ADDR32NB
        _ => return,
    };

    let ico = fs::read("assets/app.ico").expect("failed to read assets/app.ico");
    let rsrc_obj = build_icon_coff(&ico, machine, reloc_type);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let obj_path = out_dir.join("app_icon.o");
    fs::write(&obj_path, rsrc_obj).expect("failed to write app_icon.o");

    println!("cargo:rustc-link-arg={}", obj_path.display());
}

struct IconImage<'a> {
    dir_entry_prefix: [u8; 12],
    data: &'a [u8],
}

fn parse_ico(ico: &[u8]) -> Vec<IconImage<'_>> {
    assert!(ico.len() >= 6, "invalid .ico header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let kind = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(reserved == 0 && kind == 1 && count > 0, "unsupported .ico format");

    let mut images = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let entry = &ico[base..base + 16];
        let mut prefix = [0u8; 12];
        prefix.copy_from_slice(&entry[0..12]);
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        images.push(IconImage {
            dir_entry_prefix: prefix,
            data: &ico[offset..offset + size],
        });
    }
    images
}

fn push_dir_header(buf: &mut Vec<u8>, id_entries: u16) {
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
    buf.extend_from_slice(&id_entries.to_le_bytes());
}

fn push_dir_entry(buf: &mut Vec<u8>, id: u32, offset: u32, is_subdir: bool) {
    buf.extend_from_slice(&id.to_le_bytes());
    let val = if is_subdir { offset | 0x8000_0000 } else { offset };
    buf.extend_from_slice(&val.to_le_bytes());
}

fn pad4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn build_icon_coff(ico: &[u8], machine: u16, reloc_type: u16) -> Vec<u8> {
    let images = parse_ico(ico);
    let n = images.len();

    // Build RT_GROUP_ICON payload: 6-byte header + n * 14-byte GRPICONDIRENTRY
    let mut grp_data = Vec::with_capacity(6 + n * 14);
    grp_data.extend_from_slice(&0u16.to_le_bytes());
    grp_data.extend_from_slice(&1u16.to_le_bytes());
    grp_data.extend_from_slice(&(n as u16).to_le_bytes());
    for (idx, img) in images.iter().enumerate() {
        grp_data.extend_from_slice(&img.dir_entry_prefix);
        grp_data.extend_from_slice(&((idx + 1) as u16).to_le_bytes()); // nId = 1..=n
    }

    // Compute exact offsets of every directory table inside `.rsrc`
    // Layout:
    //   1. Root dir (Type): 16 + 2*8 = 32 bytes
    //   2. Type 3 (RT_ICON) Name dir: 16 + n*8 bytes
    //   3. Type 14 (RT_GROUP_ICON) Name dir: 16 + 1*8 = 24 bytes
    //   4. Lang dirs for RT_ICON #1..=n: n * (16 + 8) bytes
    //   5. Lang dir for RT_GROUP_ICON #1: 24 bytes
    //   6. IMAGE_RESOURCE_DATA_ENTRY x (n + 1): (n + 1) * 16 bytes
    //   7. Raw payloads (4-byte aligned): icon_1 .. icon_n, grp_data
    let root_off = 0usize;
    let icon_type_dir_off = root_off + 16 + 2 * 8;
    let grp_type_dir_off = icon_type_dir_off + 16 + n * 8;
    let icon_lang_dirs_off = grp_type_dir_off + 16 + 8;
    let grp_lang_dir_off = icon_lang_dirs_off + n * 24;
    let data_entries_off = grp_lang_dir_off + 24;
    let payloads_start = data_entries_off + (n + 1) * 16;

    let mut rsrc = Vec::new();
    let mut relocs: Vec<u32> = Vec::with_capacity(n + 1);

    // 1. Root directory (sorted ascending: 3 = RT_ICON, 14 = RT_GROUP_ICON)
    push_dir_header(&mut rsrc, 2);
    push_dir_entry(&mut rsrc, 3, icon_type_dir_off as u32, true);
    push_dir_entry(&mut rsrc, 14, grp_type_dir_off as u32, true);

    // 2. RT_ICON name directory (IDs 1..=n)
    assert_eq!(rsrc.len(), icon_type_dir_off);
    push_dir_header(&mut rsrc, n as u16);
    for i in 0..n {
        push_dir_entry(&mut rsrc, (i + 1) as u32, (icon_lang_dirs_off + i * 24) as u32, true);
    }

    // 3. RT_GROUP_ICON name directory (ID 1)
    assert_eq!(rsrc.len(), grp_type_dir_off);
    push_dir_header(&mut rsrc, 1);
    push_dir_entry(&mut rsrc, 1, grp_lang_dir_off as u32, true);

    // 4. Language directories for RT_ICON #1..=n (LangID 0x0409 = en-US)
    assert_eq!(rsrc.len(), icon_lang_dirs_off);
    for i in 0..n {
        push_dir_header(&mut rsrc, 1);
        push_dir_entry(&mut rsrc, 0x0409, (data_entries_off + i * 16) as u32, false);
    }

    // 5. Language directory for RT_GROUP_ICON #1
    assert_eq!(rsrc.len(), grp_lang_dir_off);
    push_dir_header(&mut rsrc, 1);
    push_dir_entry(&mut rsrc, 0x0409, (data_entries_off + n * 16) as u32, false);

    // Precompute payload offsets
    let mut payload_offsets = Vec::with_capacity(n + 1);
    let mut cursor = payloads_start;
    for img in &images {
        payload_offsets.push((cursor as u32, img.data.len() as u32));
        cursor += img.data.len();
        cursor = (cursor + 3) & !3;
    }
    payload_offsets.push((cursor as u32, grp_data.len() as u32));

    // 6. IMAGE_RESOURCE_DATA_ENTRY array + record relocation at each OffsetToData field
    assert_eq!(rsrc.len(), data_entries_off);
    for &(off, sz) in &payload_offsets {
        relocs.push(rsrc.len() as u32);
        rsrc.extend_from_slice(&off.to_le_bytes()); // OffsetToData (relocated via ADDR32NB)
        rsrc.extend_from_slice(&sz.to_le_bytes());  // Size
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
        rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved
    }

    // 7. Raw payloads
    assert_eq!(rsrc.len(), payloads_start);
    for img in &images {
        rsrc.extend_from_slice(img.data);
        pad4(&mut rsrc);
    }
    rsrc.extend_from_slice(&grp_data);
    pad4(&mut rsrc);

    // Assemble COFF object file:
    //   [20B FileHeader][40B SectionHeader][rsrc bytes][relocs * 10B][18B Symbol][4B StringTable]
    let raw_ptr = 20u32 + 40u32;
    let reloc_ptr = raw_ptr + rsrc.len() as u32;
    let sym_ptr = reloc_ptr + (relocs.len() as u32) * 10;

    let mut obj = Vec::with_capacity(sym_ptr as usize + 22);
    // COFF File Header
    obj.extend_from_slice(&machine.to_le_bytes());
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    obj.extend_from_slice(&sym_ptr.to_le_bytes());
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // Section Header: .rsrc
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes());
    obj.extend_from_slice(&raw_ptr.to_le_bytes());
    obj.extend_from_slice(&reloc_ptr.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    obj.extend_from_slice(&(relocs.len() as u16).to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // INITIALIZED_DATA | MEM_READ

    // Section data
    obj.extend_from_slice(&rsrc);

    // Relocations (10 bytes each)
    for rva_off in relocs {
        obj.extend_from_slice(&rva_off.to_le_bytes()); // VirtualAddress
        obj.extend_from_slice(&0u32.to_le_bytes());     // SymbolTableIndex (0 = .rsrc)
        obj.extend_from_slice(&reloc_type.to_le_bytes());
    }

    // Symbol Table (18 bytes): .rsrc static section symbol
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // Value
    obj.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber (1-based)
    obj.extend_from_slice(&0u16.to_le_bytes()); // Type
    obj.push(3u8);                              // IMAGE_SYM_CLASS_STATIC
    obj.push(0u8);                              // NumberOfAuxSymbols

    // Empty String Table (4-byte length = 4)
    obj.extend_from_slice(&4u32.to_le_bytes());
    obj
}
