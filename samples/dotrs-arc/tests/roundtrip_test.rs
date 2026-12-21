use alloc::format;
use alloc::string::String;
use dotrs::System::IO::{PathBuf, TempDirectory};

use crate::common::{
    check_dir_eq, check_file_eq, ensure_true, make_patterned_bytes, read_file, require_exit,
    write_file,
};

fn build_fixture_tree(root: &PathBuf) -> Result<PathBuf, String> {
    let src = root.join("payload");
    write_file(&src.join("readme.txt"), b"hello dotrs-arc!\nsecond line\n")?;
    write_file(&src.join("empty.txt"), b"")?;
    write_file(
        &src.join("sub/deep/notes.txt"),
        &make_patterned_bytes(10_000, 0),
    )?;
    write_file(
        &src.join("data/binary.bin"),
        &make_patterned_bytes(4_096, 37),
    )?;
    Ok(src)
}

fn verify_archive_roundtrip(
    bin: &PathBuf,
    temp: &TempDirectory,
    src_dir: &PathBuf,
    archive_name: &str,
    extra_pack_args: &[&str],
    label: &str,
) -> Result<(), String> {
    let archive_path = temp.path().join(archive_name);
    let out_dir = temp
        .path()
        .join(format!("out_{}", archive_name.replace('.', "_")));

    let mut pack_args = alloc::vec!["pack", archive_path.as_str()];
    for a in extra_pack_args {
        pack_args.push(*a);
    }
    pack_args.push(src_dir.as_str());
    let _ = require_exit(bin, &pack_args, 0, &format!("{label} pack"))?;

    let list_out = require_exit(
        bin,
        &["list", archive_path.as_str()],
        0,
        &format!("{label} list"),
    )?;
    let list_str = String::from_utf8_lossy(&list_out.stdout);
    ensure_true(
        list_str.contains("payload/sub/deep/notes.txt"),
        &format!("{label}: list 出力に想定エントリがありません: {list_str}"),
    )?;

    let _ = require_exit(
        bin,
        &["verify", archive_path.as_str()],
        0,
        &format!("{label} verify"),
    )?;
    let _ = require_exit(
        bin,
        &["unpack", archive_path.as_str(), "-o", out_dir.as_str()],
        0,
        &format!("{label} unpack"),
    )?;

    let restored = out_dir.join("payload");
    check_dir_eq(src_dir, &restored, label)
}

pub fn test_all_archive_formats_roundtrip(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let root = temp.path().to_path_buf();
    let src_dir = build_fixture_tree(&root)?;

    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "test_stored.zip",
        &["-m", "stored"],
        "ZIP stored",
    )?;
    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "test_deflate.zip",
        &["-m", "deflate", "-l", "6"],
        "ZIP deflate -l 6",
    )?;
    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "test_zstd3.zip",
        &["-m", "zstd", "-l", "3"],
        "ZIP zstd -l 3",
    )?;
    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "test_zstd19.zip",
        &["-m", "zstd", "-l", "19"],
        "ZIP zstd -l 19",
    )?;
    verify_archive_roundtrip(bin, &temp, &src_dir, "test.tar", &[], "TAR")?;
    verify_archive_roundtrip(bin, &temp, &src_dir, "test.tar.gz", &["-l", "6"], "TAR.GZ")?;
    verify_archive_roundtrip(bin, &temp, &src_dir, "test.tgz", &["-l", "1"], "TGZ")?;
    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "test_lv1.tar.zst",
        &["-l", "1"],
        "TAR.ZST Lv1",
    )?;
    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "test_lv19.tzst",
        &["-l", "19"],
        "TZST Lv19",
    )?;
    verify_archive_roundtrip(
        bin,
        &temp,
        &src_dir,
        "UPPER.TAR.GZ",
        &["-l", "4"],
        "大文字複合拡張子 .TAR.GZ",
    )?;

    Ok(())
}

pub fn test_single_stream_formats_roundtrip(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let src_file = temp.path().join("sample.dat");
    write_file(&src_file, &make_patterned_bytes(16_384, 9))?;

    for (ext, level, label) in [(".gz", "6", "単一 GZ"), (".zst", "19", "単一 ZST")] {
        let archive = temp.path().join(format!("sample.dat{ext}"));
        let _ = require_exit(
            bin,
            &["pack", archive.as_str(), "-l", level, src_file.as_str()],
            0,
            &format!("{label} pack"),
        )?;
        let list_out = require_exit(
            bin,
            &["list", archive.as_str()],
            0,
            &format!("{label} list"),
        )?;
        let list_str = String::from_utf8_lossy(&list_out.stdout);
        ensure_true(
            list_str.contains("合計: 1 件"),
            &format!("{label}: list 出力に合計件数がありません: {list_str}"),
        )?;
        let _ = require_exit(
            bin,
            &["verify", archive.as_str()],
            0,
            &format!("{label} verify"),
        )?;

        // 既存ディレクトリ展開時は拡張子除去名で出力される
        let out_dir = temp.path().join(format!("dir_{level}"));
        dotrs::System::IO::Directory::create_all(&out_dir)
            .map_err(|e| format!("出力ディレクトリ作成失敗: {e}"))?;
        let _ = require_exit(
            bin,
            &["unpack", archive.as_str(), "-o", out_dir.as_str()],
            0,
            &format!("{label} unpack dir"),
        )?;
        check_file_eq(
            &src_file,
            &out_dir.join("sample.dat"),
            &format!("{label} dir 復元"),
        )?;

        // 明示出力ファイルパス指定
        let out_explicit = temp.path().join(format!("explicit_{level}.bin"));
        let _ = require_exit(
            bin,
            &["unpack", archive.as_str(), "-o", out_explicit.as_str()],
            0,
            &format!("{label} unpack file"),
        )?;
        check_file_eq(&src_file, &out_explicit, &format!("{label} file 復元"))?;
    }

    // --format 明示指定が拡張子より優先されること
    let custom_name = temp.path().join("archive.bin");
    let _ = require_exit(
        bin,
        &[
            "pack",
            "--format",
            "tzst",
            "-l",
            "3",
            custom_name.as_str(),
            src_file.as_str(),
        ],
        0,
        "--format tzst 作成",
    )?;
    let _ = require_exit(
        bin,
        &["verify", "--format", "tar.zst", custom_name.as_str()],
        0,
        "--format tar.zst 検証",
    )?;

    // 自己再帰混入防止の確認
    let self_dir = temp.path().join("self_src");
    write_file(&self_dir.join("a.txt"), b"alpha")?;
    let self_zip = self_dir.join("self.zip");
    let _ = require_exit(
        bin,
        &["pack", self_zip.as_str(), self_dir.as_str()],
        0,
        "自己再帰防止 pack",
    )?;
    let list_self = require_exit(bin, &["list", self_zip.as_str()], 0, "自己再帰防止 list")?;
    let list_self_str = String::from_utf8_lossy(&list_self.stdout);
    ensure_true(
        !list_self_str.contains("self.zip"),
        &format!("出力アーカイブ自身が混入しています: {list_self_str}"),
    )?;
    ensure_true(
        !read_file(&self_zip)?.is_empty(),
        "自己再帰防止 ZIP が空です",
    )?;

    Ok(())
}
