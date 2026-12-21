use alloc::format;
use alloc::string::String;
use alloc::vec;
use dotrs::System::IO::{File, PathBuf, TempDirectory};

use crate::common::{
    create_single_zip_with_names, ensure_true, read_file, replace_bytes_all, require_exit,
    write_file,
};

pub fn test_zip_slip_blocked(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let sub = temp.path().join("sandbox");
    let slip_zip = sub.join("slip.zip");
    create_single_zip_with_names(&slip_zip, &[("aa/escape.txt", b"evil")])?;

    let mut raw = read_file(&slip_zip)?;
    let replaced = replace_bytes_all(&mut raw, b"aa/escape.txt", b"../escape.txt");
    ensure_true(
        replaced >= 2,
        &format!("Zip Slip パッチ箇所数が不足しています (count={replaced})"),
    )?;
    write_file(&slip_zip, &raw)?;

    let _ = require_exit(
        bin,
        &["verify", slip_zip.as_str()],
        1,
        "Zip Slip verify 拒否",
    )?;
    let dest = sub.join("dest");
    let _ = require_exit(
        bin,
        &["unpack", slip_zip.as_str(), "-o", dest.as_str()],
        1,
        "Zip Slip unpack 拒否",
    )?;
    ensure_true(
        !File::exists(&sub.join("escape.txt")),
        "Zip Slip により展開先外ファイルが作成されました",
    )?;
    Ok(())
}

pub fn test_quota_and_corruption_blocked(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let big_src = temp.path().join("big.bin");
    write_file(&big_src, &vec![b'A'; 128 * 1024])?;

    let gz_arc = temp.path().join("big.gz");
    let zst_arc = temp.path().join("big.zst");
    let zip_arc = temp.path().join("big.zip");
    let _ = require_exit(
        bin,
        &["pack", gz_arc.as_str(), big_src.as_str()],
        0,
        "big.gz pack",
    )?;
    let _ = require_exit(
        bin,
        &["pack", zst_arc.as_str(), big_src.as_str()],
        0,
        "big.zst pack",
    )?;
    let _ = require_exit(
        bin,
        &["pack", zip_arc.as_str(), big_src.as_str()],
        0,
        "big.zip pack",
    )?;

    let out_gz = temp.path().join("out_gz.bin");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            gz_arc.as_str(),
            "-o",
            out_gz.as_str(),
            "--max-size",
            "1024",
        ],
        1,
        "GZ --max-size 遮断",
    )?;
    ensure_true(
        !File::exists(&out_gz),
        "GZ 上限超過時に書きかけファイルが残っています",
    )?;

    let out_zst = temp.path().join("out_zst.bin");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            zst_arc.as_str(),
            "-o",
            out_zst.as_str(),
            "--max-size",
            "1024",
        ],
        1,
        "ZST --max-size 遮断",
    )?;
    ensure_true(
        !File::exists(&out_zst),
        "ZST 上限超過時に書きかけファイルが残っています",
    )?;

    let out_ratio = temp.path().join("out_ratio.bin");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            gz_arc.as_str(),
            "-o",
            out_ratio.as_str(),
            "--max-ratio",
            "2",
        ],
        1,
        "GZ --max-ratio 遮断",
    )?;
    ensure_true(
        !File::exists(&out_ratio),
        "GZ 圧縮率超過時に書きかけファイルが残っています",
    )?;

    let out_zip = temp.path().join("out_zip_dir");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            zip_arc.as_str(),
            "-o",
            out_zip.as_str(),
            "--max-size",
            "1024",
        ],
        1,
        "ZIP --max-size 遮断",
    )?;

    // --max-files 超過
    let multi_zip = temp.path().join("multi.zip");
    create_single_zip_with_names(
        &multi_zip,
        &[
            ("a.txt", b"1"),
            ("b.txt", b"2"),
            ("c.txt", b"3"),
            ("d.txt", b"4"),
        ],
    )?;
    let _ = require_exit(
        bin,
        &[
            "unpack",
            multi_zip.as_str(),
            "-o",
            temp.path().join("out_multi").as_str(),
            "--max-files",
            "2",
        ],
        1,
        "ZIP --max-files 遮断",
    )?;
    let out_mf0 = temp.path().join("out_mf0.bin");
    let _ = require_exit(
        bin,
        &[
            "unpack",
            gz_arc.as_str(),
            "-o",
            out_mf0.as_str(),
            "--max-files",
            "0",
        ],
        1,
        "GZ --max-files 0 遮断",
    )?;
    ensure_true(
        !File::exists(&out_mf0),
        "max-files=0 時にファイルが作成されました",
    )?;

    // 破損アーカイブ（GZip トレーラ改ざん）
    let mut corrupt_gz = read_file(&gz_arc)?;
    if let Some(last) = corrupt_gz.last_mut() {
        *last ^= 0xFF;
    }
    let bad_gz = temp.path().join("bad.gz");
    write_file(&bad_gz, &corrupt_gz)?;
    let _ = require_exit(bin, &["verify", bad_gz.as_str()], 1, "破損 GZ verify 拒否")?;
    let bad_gz_out = temp.path().join("bad_gz.out");
    let _ = require_exit(
        bin,
        &["unpack", bad_gz.as_str(), "-o", bad_gz_out.as_str()],
        1,
        "破損 GZ unpack 拒否",
    )?;
    ensure_true(
        !File::exists(&bad_gz_out),
        "破損 GZ 失敗時に書きかけファイルが残っています",
    )?;

    // 破損 .tar.zst（末尾チェックサム改ざん）
    let src_dir = temp.path().join("tsrc");
    write_file(&src_dir.join("x.txt"), b"checksum-test-payload")?;
    let tar_zst = temp.path().join("good.tar.zst");
    let _ = require_exit(
        bin,
        &["pack", tar_zst.as_str(), src_dir.as_str()],
        0,
        "tar.zst pack",
    )?;
    let mut corrupt_tz = read_file(&tar_zst)?;
    if let Some(last) = corrupt_tz.last_mut() {
        *last ^= 0xFF;
    }
    let bad_tz = temp.path().join("bad.tar.zst");
    write_file(&bad_tz, &corrupt_tz)?;
    let _ = require_exit(
        bin,
        &["verify", bad_tz.as_str()],
        1,
        "破損 tar.zst verify 拒否",
    )?;

    Ok(())
}

pub fn test_force_overwrite_and_cli_errors(bin: &PathBuf) -> Result<(), String> {
    let temp = TempDirectory::create().map_err(|e| format!("一時ディレクトリ作成失敗: {e}"))?;
    let src = temp.path().join("input.txt");
    let dir = temp.path().join("dir_input");
    write_file(&src, b"hello force check")?;
    write_file(&dir.join("inner.txt"), b"inside dir")?;

    let zip = temp.path().join("exists.zip");
    let _ = require_exit(bin, &["pack", zip.as_str(), src.as_str()], 0, "初回 pack")?;
    let _ = require_exit(
        bin,
        &["pack", zip.as_str(), src.as_str()],
        1,
        "--force 無し上書き拒否",
    )?;
    let _ = require_exit(
        bin,
        &["pack", "-f", zip.as_str(), src.as_str()],
        0,
        "--force 付き上書き許可",
    )?;

    // ヘルプ / バージョン
    let h = require_exit(bin, &["--help"], 0, "--help")?;
    ensure_true(
        String::from_utf8_lossy(&h.stdout).contains("dotrs-arc"),
        "--help 出力に dotrs-arc が含まれていません",
    )?;
    let _ = require_exit(bin, &["-h"], 0, "-h")?;
    let _ = require_exit(bin, &["help"], 0, "help")?;
    let v = require_exit(bin, &["--version"], 0, "--version")?;
    ensure_true(
        String::from_utf8_lossy(&v.stdout).contains("0.1.0"),
        "--version 出力に 0.1.0 が含まれていません",
    )?;
    let _ = require_exit(bin, &["-V"], 0, "-V")?;
    let _ = require_exit(bin, &["version"], 0, "version")?;

    // 不正オプション・組み合わせ（終了コード 2）
    let _ = require_exit(bin, &[], 2, "引数なし")?;
    let _ = require_exit(bin, &["unknown-cmd"], 2, "不明サブコマンド")?;
    let _ = require_exit(
        bin,
        &["pack", "--unknown-flag", "a.zip", src.as_str()],
        2,
        "不明オプション",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("a.tar").as_str(),
            "--legacy-jp",
            src.as_str(),
        ],
        2,
        ".tar + --legacy-jp",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("a.tar.gz").as_str(),
            "-m",
            "zstd",
            src.as_str(),
        ],
        2,
        ".tar.gz + -m zstd",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("a.zip").as_str(),
            "-D",
            src.as_str(),
            src.as_str(),
        ],
        2,
        ".zip + -D",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("a.gz").as_str(),
            "-l",
            "10",
            src.as_str(),
        ],
        2,
        ".gz + -l 10",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("a.zst").as_str(),
            "-l",
            "0",
            src.as_str(),
        ],
        2,
        ".zst + -l 0",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("a.tar").as_str(),
            "-l",
            "3",
            src.as_str(),
        ],
        2,
        ".tar + -l 3",
    )?;
    let _ = require_exit(
        bin,
        &[
            "pack",
            temp.path().join("multi.gz").as_str(),
            src.as_str(),
            src.as_str(),
        ],
        2,
        ".gz 複数入力",
    )?;
    let _ = require_exit(
        bin,
        &["pack", temp.path().join("dir.zst").as_str(), dir.as_str()],
        2,
        ".zst ディレクトリ入力",
    )?;
    let _ = require_exit(
        bin,
        &["unpack", zip.as_str(), "-D", src.as_str()],
        2,
        "unpack .zip + -D",
    )?;

    Ok(())
}
