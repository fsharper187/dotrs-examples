use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Environment;
use dotrs::System::IO::{Directory, File, PathBuf, TempDirectory};
use dotrs::System::Text::Encoding;

use crate::common::{
    check_dir_eq, check_file_eq, create_single_zip_with_names, ensure_true, make_patterned_bytes,
    read_dir_names, read_file, require_exit, write_file,
};

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let &[b0, b1] = bytes.get(off..end)? else {
        return None;
    };
    Some(u16::from_le_bytes([b0, b1]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let &[b0, b1, b2, b3] = bytes.get(off..end)? else {
        return None;
    };
    Some(u32::from_le_bytes([b0, b1, b2, b3]))
}

fn has_7075_utf8_extra(extra: &[u8], expected_utf8: &[u8]) -> bool {
    let mut off = 0usize;
    while off.saturating_add(4) <= extra.len() {
        let Some(tag) = read_u16_le(extra, off) else {
            return false;
        };
        let Some(sz) = read_u16_le(extra, off.saturating_add(2)) else {
            return false;
        };
        let data_start = off.saturating_add(4);
        let data_end = data_start.saturating_add(usize::from(sz));
        let Some(payload) = extra.get(data_start..data_end) else {
            return false;
        };
        if tag == 0x7075 && payload.len() >= 5 {
            let ver = payload.first().copied();
            let utf8 = payload.get(5..).unwrap_or(&[]);
            if ver == Some(1) && utf8 == expected_utf8 {
                return true;
            }
        }
        off = data_end;
    }
    false
}

fn verify_legacy_jp_binary_structure(zip_bytes: &[u8], entry_utf8: &str) -> Result<(), String> {
    let expected_cp932 = Encoding::ShiftJis
        .encode(entry_utf8)
        .map_err(|e| format!("CP932 エンコード失敗: {e}"))?;
    let expected_utf8 = entry_utf8.as_bytes();

    let mut found_lfh = false;
    let mut found_cdh = false;
    let mut pos = 0usize;

    while pos.saturating_add(4) <= zip_bytes.len() {
        let Some(sig) = read_u32_le(zip_bytes, pos) else {
            break;
        };
        if sig == 0x0403_4B50 {
            let gp_flag = read_u16_le(zip_bytes, pos.saturating_add(6)).unwrap_or(0xFFFF);
            let comp_size = read_u32_le(zip_bytes, pos.saturating_add(18)).unwrap_or(0);
            let fn_len = usize::from(read_u16_le(zip_bytes, pos.saturating_add(26)).unwrap_or(0));
            let ex_len = usize::from(read_u16_le(zip_bytes, pos.saturating_add(28)).unwrap_or(0));
            let fn_start = pos.saturating_add(30);
            let fn_end = fn_start.saturating_add(fn_len);
            let ex_end = fn_end.saturating_add(ex_len);
            let raw_name = zip_bytes.get(fn_start..fn_end).unwrap_or(&[]);
            let extra = zip_bytes.get(fn_end..ex_end).unwrap_or(&[]);
            if raw_name == expected_cp932.as_slice() {
                ensure_true(
                    (gp_flag & 0x0800) == 0,
                    "LFH の Bit 11 (UTF-8 フラグ) が OFF になっていません",
                )?;
                ensure_true(
                    has_7075_utf8_extra(extra, expected_utf8),
                    "LFH の 0x7075 拡張フィールドに UTF-8 パスがありません",
                )?;
                found_lfh = true;
            }
            pos = ex_end.saturating_add(comp_size as usize);
            continue;
        }
        if sig == 0x0201_4B50 {
            let gp_flag = read_u16_le(zip_bytes, pos.saturating_add(8)).unwrap_or(0xFFFF);
            let fn_len = usize::from(read_u16_le(zip_bytes, pos.saturating_add(28)).unwrap_or(0));
            let ex_len = usize::from(read_u16_le(zip_bytes, pos.saturating_add(30)).unwrap_or(0));
            let cm_len = usize::from(read_u16_le(zip_bytes, pos.saturating_add(32)).unwrap_or(0));
            let fn_start = pos.saturating_add(46);
            let fn_end = fn_start.saturating_add(fn_len);
            let ex_end = fn_end.saturating_add(ex_len);
            let raw_name = zip_bytes.get(fn_start..fn_end).unwrap_or(&[]);
            let extra = zip_bytes.get(fn_end..ex_end).unwrap_or(&[]);
            if raw_name == expected_cp932.as_slice() {
                ensure_true(
                    (gp_flag & 0x0800) == 0,
                    "CDH の Bit 11 (UTF-8 フラグ) が OFF になっていません",
                )?;
                ensure_true(
                    has_7075_utf8_extra(extra, expected_utf8),
                    "CDH の 0x7075 拡張フィールドに UTF-8 パスがありません",
                )?;
                found_cdh = true;
            }
            pos = ex_end.saturating_add(cm_len);
            continue;
        }
        break;
    }

    ensure_true(
        found_lfh,
        "LFH に CP932 形式の日本語エントリが見つかりません",
    )?;
    ensure_true(
        found_cdh,
        "CDH に CP932 形式の日本語エントリが見つかりません",
    )?;
    Ok(())
}

pub fn test_japanese_paths_and_legacy_jp(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let src_dir = temp.path().join("日本語資料");
    let memo_path = src_dir.join("サブ階層/確認メモ.txt");
    write_file(&memo_path, "日本語本文の往復テスト\n".as_bytes())?;

    // 通常 ZIP / TAR / TAR.ZST PAX 往復
    for ext in [".zip", ".tar", ".tar.zst"] {
        let arc = temp.path().join(format!("jp{ext}"));
        let out_dir = temp
            .path()
            .join(format!("jp_out_{}", ext.replace('.', "_")));
        let _ = require_exit(
            bin,
            &["pack", arc.as_str(), src_dir.as_str()],
            0,
            "日本語 pack",
        )?;
        let _ = require_exit(bin, &["verify", arc.as_str()], 0, "日本語 verify")?;
        let _ = require_exit(
            bin,
            &["unpack", arc.as_str(), "-o", out_dir.as_str()],
            0,
            "日本語 unpack",
        )?;
        check_dir_eq(
            &src_dir,
            &out_dir.join("日本語資料"),
            &format!("日本語往復 {ext}"),
        )?;
    }

    // --legacy-jp バイナリ構造検証と復元
    let legacy_zip = temp.path().join("legacy.zip");
    let _ = require_exit(
        bin,
        &[
            "pack",
            legacy_zip.as_str(),
            "-m",
            "deflate",
            "--legacy-jp",
            src_dir.as_str(),
        ],
        0,
        "legacy-jp pack",
    )?;
    let raw_zip = read_file(&legacy_zip)?;
    verify_legacy_jp_binary_structure(&raw_zip, "日本語資料/サブ階層/確認メモ.txt")?;

    let legacy_out = temp.path().join("legacy_out");
    let _ = require_exit(
        bin,
        &["unpack", legacy_zip.as_str(), "-o", legacy_out.as_str()],
        0,
        "legacy-jp unpack",
    )?;
    check_dir_eq(&src_dir, &legacy_out.join("日本語資料"), "legacy-jp 復元")?;
    Ok(())
}

pub fn test_nfd_three_modes(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let nfd_name = "か\u{3099}き_ハ\u{309A}ヒ_\u{309B}\u{FF9E}.txt";
    let nfc_name = "がき_パヒ_\u{309B}\u{FF9E}.txt";
    let payload = b"nfd-mode-check";

    let zip_plain = temp.path().join("plain_nfd.zip");
    create_single_zip_with_names(&zip_plain, &[(nfd_name, payload)])?;

    let zip_macos = temp.path().join("macos_nfd.zip");
    create_single_zip_with_names(
        &zip_macos,
        &[
            ("__MACOSX/._meta", b"m".as_slice()),
            (nfd_name, payload.as_slice()),
        ],
    )?;

    // list モード検証
    let list_pres = require_exit(
        bin,
        &["list", "--nfd", "preserve", zip_plain.as_str()],
        0,
        "list preserve",
    )?;
    ensure_true(
        String::from_utf8_lossy(&list_pres.stdout).contains(nfd_name),
        "list --nfd preserve で NFD が保持されていません",
    )?;

    let list_comp = require_exit(
        bin,
        &["list", "--nfd", "compose", zip_plain.as_str()],
        0,
        "list compose",
    )?;
    ensure_true(
        String::from_utf8_lossy(&list_comp.stdout).contains(nfc_name),
        "list --nfd compose で結合濁点・半濁点が合成されていません（または単独濁点が変化しています）",
    )?;

    let list_mac_auto = require_exit(
        bin,
        &["list", "--nfd", "auto", zip_macos.as_str()],
        0,
        "list macos auto",
    )?;
    ensure_true(
        String::from_utf8_lossy(&list_mac_auto.stdout).contains(nfc_name),
        "macOS シグネチャ付き list --nfd auto で合成されていません",
    )?;

    // unpack モード検証（preserve / compose / auto）
    let out_pres = temp.path().join("out_pres");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            "--nfd",
            "preserve",
            zip_plain.as_str(),
            "-o",
            out_pres.as_str(),
        ],
        0,
        "unpack preserve",
    )?;
    let pres_names = read_dir_names(&out_pres.as_path())?;
    ensure_true(
        pres_names == alloc::vec![String::from(nfd_name)],
        &format!("unpack --nfd preserve ファイル名不一致: {:?}", pres_names),
    )?;

    let out_comp = temp.path().join("out_comp");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            "--nfd",
            "compose",
            zip_plain.as_str(),
            "-o",
            out_comp.as_str(),
        ],
        0,
        "unpack compose",
    )?;
    let comp_names = read_dir_names(&out_comp.as_path())?;
    ensure_true(
        comp_names == alloc::vec![String::from(nfc_name)],
        &format!("unpack --nfd compose ファイル名不一致: {:?}", comp_names),
    )?;

    let out_auto_plain = temp.path().join("out_auto_plain");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            "--nfd",
            "auto",
            zip_plain.as_str(),
            "-o",
            out_auto_plain.as_str(),
        ],
        0,
        "unpack auto plain",
    )?;
    let expected_plain_auto = if Environment::is_windows() {
        nfc_name
    } else {
        nfd_name
    };
    let auto_plain_names = read_dir_names(&out_auto_plain.as_path())?;
    ensure_true(
        auto_plain_names == alloc::vec![String::from(expected_plain_auto)],
        &format!(
            "unpack --nfd auto (plain) ファイル名不一致: {:?}",
            auto_plain_names
        ),
    )?;

    let out_auto_mac = temp.path().join("out_auto_mac");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            "--nfd",
            "auto",
            zip_macos.as_str(),
            "-o",
            out_auto_mac.as_str(),
        ],
        0,
        "unpack auto macos",
    )?;
    ensure_true(
        File::exists_safe(&out_auto_mac.join(nfc_name)),
        "macOS シグネチャ付き unpack --nfd auto で合成名ファイルが見つかりません",
    )?;

    Ok(())
}

trait FileExistsHelper {
    fn exists_safe(path: &PathBuf) -> bool;
}

impl FileExistsHelper for File {
    fn exists_safe(path: &PathBuf) -> bool {
        Directory::exists(path) || File::exists(path)
    }
}

pub fn test_fastcover_dict_train_e2e(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let corpus = temp.path().join("corpus");
    for i in 0u8..16 {
        let mut content = String::from(
            "{\"service\":\"dotrs-arc\",\"region\":\"ap-northeast-1\",\"status\":\"ok\",\"schema\":\"v1\",\"message\":\"repeated structured payload for fastcover dictionary training\",",
        );
        content.push_str(&format!("\"seq\":{i},\"pad\":\""));
        let mut extra = make_patterned_bytes(700, i);
        for b in &mut extra {
            *b = b'a'.wrapping_add(*b % 20);
        }
        if let Ok(s) = core::str::from_utf8(&extra) {
            content.push_str(s);
        }
        content.push_str("\"}");
        write_file(
            &corpus.join(format!("sample_{i:02}.json")),
            content.as_bytes(),
        )?;
    }

    let dict_path = temp.path().join("trained.dict");
    let train_out = require_exit(
        bin,
        &[
            "dict-train",
            "-o",
            dict_path.as_str(),
            "--max-dict-size",
            "16384",
            corpus.as_str(),
        ],
        0,
        "dict-train",
    )?;
    ensure_true(
        String::from_utf8_lossy(&train_out.stdout).contains("Dictionary ID"),
        "dict-train 出力に Dictionary ID がありません",
    )?;
    let dict_bytes = read_file(&dict_path)?;
    ensure_true(
        dict_bytes.get(0..4) == Some(&[0x37, 0xA4, 0x30, 0xEC]),
        "生成辞書の先頭マジックが 0xEC30A437 (LE) ではありません",
    )?;

    // 単一 .zst + 辞書
    let target = corpus.join("sample_00.json");
    let zst_arc = temp.path().join("with_dict.zst");
    let _ = require_exit(
        bin,
        &[
            "pack",
            zst_arc.as_str(),
            "-D",
            dict_path.as_str(),
            target.as_str(),
        ],
        0,
        "辞書付き .zst pack",
    )?;
    let _ = require_exit(
        bin,
        &["verify", zst_arc.as_str(), "-D", dict_path.as_str()],
        0,
        "辞書付き .zst verify",
    )?;
    let zst_restored = temp.path().join("zst_restored.json");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            zst_arc.as_str(),
            "-D",
            dict_path.as_str(),
            "-o",
            zst_restored.as_str(),
        ],
        0,
        "辞書付き .zst unpack",
    )?;
    check_file_eq(&target, &zst_restored, "辞書付き .zst 復元")?;

    // 辞書未指定での unpack は終了コード 1 で失敗し、書きかけファイルを残さない
    let zst_no_dict = temp.path().join("zst_no_dict.json");
    let _ = require_exit(
        bin,
        &["unpack", zst_arc.as_str(), "-o", zst_no_dict.as_str()],
        1,
        "辞書未指定 .zst unpack 拒否",
    )?;
    ensure_true(
        !File::exists(&zst_no_dict),
        "辞書未指定失敗時に出力ファイルが残っています",
    )?;

    // .tar.zst + 辞書
    let tar_zst_arc = temp.path().join("with_dict.tar.zst");
    let _ = require_exit(
        bin,
        &[
            "pack",
            tar_zst_arc.as_str(),
            "-D",
            dict_path.as_str(),
            corpus.as_str(),
        ],
        0,
        "辞書付き .tar.zst pack",
    )?;
    let _ = require_exit(
        bin,
        &["verify", tar_zst_arc.as_str(), "-D", dict_path.as_str()],
        0,
        "辞書付き .tar.zst verify",
    )?;
    let tar_out = temp.path().join("tar_dict_out");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            tar_zst_arc.as_str(),
            "-D",
            dict_path.as_str(),
            "-o",
            tar_out.as_str(),
        ],
        0,
        "辞書付き .tar.zst unpack",
    )?;
    check_dir_eq(&corpus, &tar_out.join("corpus"), "辞書付き .tar.zst 復元")?;

    let tar_no_dict = temp.path().join("tar_no_dict_out");
    let _ = require_exit(
        bin,
        &["unpack", tar_zst_arc.as_str(), "-o", tar_no_dict.as_str()],
        1,
        "辞書未指定 .tar.zst unpack 拒否",
    )?;

    let _: Vec<u8> = dict_bytes;
    Ok(())
}
