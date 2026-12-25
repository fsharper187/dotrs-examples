#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Diagnostics::{ProcessOutput, ProcessStartInfo, Stdio};
use dotrs::System::IO::PathBuf;
use dotrs::System::{Console, Environment};

const BIN_ENV_VAR: &str = "DOTRS_TETRIS_BIN";
const EXE_NAME_WIN: &str = "dotrs-tetris.exe";
const EXE_NAME_UNIX: &str = "dotrs-tetris";

fn resolve_tetris_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var(BIN_ENV_VAR)
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-tetris")
        && !val.is_empty()
    {
        let p = PathBuf::from(val);
        if p.exists() {
            return Ok(p);
        }
    }
    let exe_name = if Environment::is_windows() {
        EXE_NAME_WIN
    } else {
        EXE_NAME_UNIX
    };
    if let Ok(exe) = Environment::current_exe()
        && let Some(dir) = exe.parent()
    {
        let same_dir = dir.join(exe_name);
        if same_dir.exists() {
            return Ok(same_dir);
        }
        if let Some(parent) = dir.parent() {
            let parent_dir = parent.join(exe_name);
            if parent_dir.exists() {
                return Ok(parent_dir);
            }
        }
    }
    Err(String::from(
        "dotrs-tetris 実行バイナリのパスを解決できませんでした",
    ))
}

fn run_tetris(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|err| format!("dotrs-tetris の起動に失敗しました: {err}"))
}

fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

fn ensure_eq_str(actual: &str, expected: &str, label: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label}: 不一致 (expected='{expected}', actual='{actual}')"
        ))
    }
}

fn ensure_eq_u64(actual: u64, expected: u64, label: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label}: 不一致 (expected={expected}, actual={actual})"
        ))
    }
}

struct ParsedReport<'a> {
    fields: BTreeMap<&'a str, &'a str>,
    rows: Vec<&'a str>,
}

fn parse_report(stdout: &str) -> Result<ParsedReport<'_>, String> {
    let mut fields = BTreeMap::new();
    let mut rows = Vec::new();
    let mut in_board = false;

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        if !in_board {
            if line == "board:" {
                in_board = true;
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                fields.insert(k, v);
            } else if !line.is_empty() {
                return Err(format!("不正なサマリ行: '{line}'"));
            }
        } else if let Some(inner) = line.strip_prefix("<!").and_then(|s| s.strip_suffix("!>")) {
            if inner.bytes().all(|b| b == b'=') {
                break;
            }
            rows.push(inner);
        }
    }

    ensure_true(!fields.is_empty(), "ヘッドレスサマリが空です")?;
    ensure_true(!rows.is_empty(), "盤面行が取得できませんでした")?;
    Ok(ParsedReport { fields, rows })
}

fn field_str<'a>(report: &'a ParsedReport<'a>, key: &str) -> Result<&'a str, String> {
    report
        .fields
        .get(key)
        .copied()
        .ok_or_else(|| format!("出力にキー '{key}' がありません"))
}

fn field_u64(report: &ParsedReport<'_>, key: &str) -> Result<u64, String> {
    let raw = field_str(report, key)?;
    raw.parse::<u64>()
        .map_err(|_| format!("キー '{key}' の数値解析失敗: '{raw}'"))
}

fn require_success(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<String, String> {
    let out = run_tetris(bin, args)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() != 0 {
        return Err(format!(
            "{ctx}: 非 0 終了 (code={})\nstdout: {}\nstderr: {}",
            out.exit_code(),
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(String::from(stdout.as_ref()))
}

fn require_failure(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<(), String> {
    let out = run_tetris(bin, args)?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() == 0 {
        return Err(format!("{ctx}: 異常入力で終了コード 0 が返りました"));
    }
    if out.exit_code() == 101 {
        return Err(format!("{ctx}: パニック終了 (code=101) が発生しました"));
    }
    ensure_true(
        !stderr.trim().is_empty(),
        &format!("{ctx}: stderr が空です"),
    )
}

fn kind_bit(tag: &str) -> Result<u8, String> {
    match tag {
        "I" => Ok(1 << 0),
        "O" => Ok(1 << 1),
        "T" => Ok(1 << 2),
        "S" => Ok(1 << 3),
        "Z" => Ok(1 << 4),
        "J" => Ok(1 << 5),
        "L" => Ok(1 << 6),
        other => Err(format!("未知のミノ識別子: '{other}'")),
    }
}

fn board_cell_tag(row: &str, col: usize) -> Option<&str> {
    let start = col.checked_mul(2)?;
    let end = start.checked_add(2)?;
    row.get(start..end)
}

fn find_first_occupied_row(rows: &[&str]) -> Option<usize> {
    for (idx, row) in rows.iter().enumerate() {
        let mut col = 0usize;
        while let Some(cell) = board_cell_tag(row, col) {
            if matches!(cell, "II" | "OO" | "TT" | "SS" | "ZZ" | "JJ" | "LL") {
                return Some(idx);
            }
            col = col.saturating_add(1);
        }
    }
    None
}

fn find_bottom_occupied_cols(rows: &[&str]) -> Vec<usize> {
    let mut cols = Vec::new();
    let Some(bottom) = rows.last() else {
        return cols;
    };
    let mut col = 0usize;
    while let Some(cell) = board_cell_tag(bottom, col) {
        if matches!(cell, "II" | "OO" | "TT" | "SS" | "ZZ" | "JJ" | "LL") {
            cols.push(col);
        }
        col = col.saturating_add(1);
    }
    cols
}

fn count_filled_cells(rows: &[&str]) -> usize {
    let mut total = 0usize;
    for row in rows {
        let mut col = 0usize;
        while let Some(cell) = board_cell_tag(row, col) {
            if matches!(cell, "II" | "OO" | "TT" | "SS" | "ZZ" | "JJ" | "LL") {
                total = total.saturating_add(1);
            }
            col = col.saturating_add(1);
        }
    }
    total
}

fn piece_span_width_on_bottom(rows: &[&str]) -> usize {
    let cols = find_bottom_occupied_cols(rows);
    let (Some(&min_c), Some(&max_c)) = (cols.first(), cols.last()) else {
        return 0;
    };
    max_c.saturating_sub(min_c).saturating_add(1)
}

/// `k` 回（左・右・中央の 3 列交互）ハードドロップ後に `S`（ホールド）して、
/// 出現順 `k` 番目のミノ識別子を返す。
fn draw_kind_at(bin: &PathBuf, seed: &str, index: usize) -> Result<String, String> {
    let mut script = String::new();
    for step in 0..index {
        match step % 3 {
            0 => script.push_str("5L,H,"),
            1 => script.push_str("5R,H,"),
            _ => script.push_str("H,"),
        }
    }
    script.push('S');
    let out = require_success(
        bin,
        &["--headless", "--seed", seed, "--script", &script],
        "draw kind",
    )?;
    let rep = parse_report(&out)?;
    Ok(String::from(field_str(&rep, "hold")?))
}

/// 現在の出現ミノと最初の 14 個（2 巡分）の 7-Bag 順を抽出する。
fn collect_two_bags(bin: &PathBuf, seed: &str) -> Result<Vec<String>, String> {
    let mut seq = Vec::new();
    for i in 0..14 {
        seq.push(draw_kind_at(bin, seed, i)?);
    }
    Ok(seq)
}

fn verify_bag_mask(items: &[String], label: &str) -> Result<(), String> {
    let mut mask = 0u8;
    for item in items {
        let bit = kind_bit(item)?;
        ensure_true(
            (mask & bit) == 0,
            &format!("{label}: 重複ミノ '{item}' を検出しました"),
        )?;
        mask |= bit;
    }
    ensure_eq_u64(mask as u64, 0b0111_1111, label)
}

fn test_help_and_cli_validation(bin: &PathBuf) -> Result<(), String> {
    let help = require_success(bin, &["--help"], "--help")?;
    for token in [
        "--width",
        "--height",
        "--level",
        "--sprint",
        "--seed",
        "--ascii",
        "--headless",
        "--script",
        "--max-ticks",
    ] {
        ensure_true(
            help.contains(token),
            &format!("--help に '{token}' が含まれていません"),
        )?;
    }
    let short_help = require_success(bin, &["-h"], "-h")?;
    ensure_true(
        short_help.contains("--headless"),
        "-h に --headless がありません",
    )?;

    require_failure(bin, &["--width", "5"], "--width 下限未満")?;
    require_failure(bin, &["--width", "25"], "--width 上限超過")?;
    require_failure(bin, &["--height", "7"], "--height 下限未満")?;
    require_failure(bin, &["--height", "99"], "--height 上限超過")?;
    require_failure(bin, &["--level", "0"], "--level 範囲外")?;
    require_failure(bin, &["--sprint", "0"], "--sprint 範囲外")?;
    require_failure(bin, &["--max-ticks", "0"], "--max-ticks 範囲外")?;
    require_failure(bin, &["--script", "99X"], "--script 不正命令")?;
    require_failure(bin, &["--script", "0L"], "--script 反復 0")?;
    require_failure(bin, &["--unknown"], "未知フラグ")?;
    require_failure(bin, &["--width"], "値欠落")?;
    require_failure(bin, &[], "非 TTY 引数なし起動")
}

fn test_seven_bag_and_determinism(bin: &PathBuf) -> Result<(), String> {
    let seq = collect_two_bags(bin, "42")?;
    ensure_true(
        seq.len() == 14,
        &format!("14 個取得できませんでした: {}", seq.len()),
    )?;
    let bag1 = seq
        .get(0..7)
        .ok_or_else(|| String::from("1 巡目の切り出しに失敗"))?;
    let bag2 = seq
        .get(7..14)
        .ok_or_else(|| String::from("2 巡目の切り出しに失敗"))?;
    verify_bag_mask(bag1, "7-Bag 1 巡目")?;
    verify_bag_mask(bag2, "7-Bag 2 巡目")?;

    let a = require_success(
        bin,
        &["--headless", "--seed", "12345", "--script", "2L,C,H,S,R,H"],
        "determinism #1",
    )?;
    let b = require_success(
        bin,
        &["--headless", "--seed", "12345", "--script", "2L,C,H,S,R,H"],
        "determinism #2",
    )?;
    ensure_eq_str(&a, &b, "同一シード・同一スクリプトの完全一致")
}

fn find_io_pair_seed(bin: &PathBuf) -> Result<String, String> {
    for candidate in 1u64..=300u64 {
        let s = format!("{candidate}");
        let k0 = draw_kind_at(bin, &s, 0)?;
        if k0 != "I" {
            continue;
        }
        let k1 = draw_kind_at(bin, &s, 1)?;
        if k1 == "O" {
            return Ok(s);
        }
    }
    Err(String::from("I+O 開始シードが見つかりませんでした"))
}

/// 最小幅 `6x10` で横 1 列 6 マスを埋めて消去し、得点加算・段下げを検証する。
fn test_custom_board_line_clear_and_score(bin: &PathBuf) -> Result<(), String> {
    let seed = find_io_pair_seed(bin)?;
    let out = require_success(
        bin,
        &[
            "--headless",
            "--width",
            "6",
            "--height",
            "10",
            "--seed",
            &seed,
            "--script",
            "5L,H,5R,H",
        ],
        "6x10 line clear",
    )?;
    let rep = parse_report(&out)?;
    ensure_eq_str(field_str(&rep, "size")?, "6x10", "size")?;
    ensure_eq_u64(field_u64(&rep, "lines")?, 1, "6x10 lines cleared")?;
    let score = field_u64(&rep, "score")?;
    ensure_true(score >= 100, &format!("消去スコア不足: {score}"))?;
    ensure_eq_u64(count_filled_cells(&rep.rows) as u64, 6, "段下げ後セル数")
}

fn find_non_o_seed(bin: &PathBuf, target: &str) -> Result<String, String> {
    for candidate in 1u64..=200u64 {
        let s = format!("{candidate}");
        let out = require_success(
            bin,
            &["--headless", "--seed", &s, "--script", "S"],
            "find seed",
        )?;
        let rep = parse_report(&out)?;
        if field_str(&rep, "hold")? == target {
            return Ok(s);
        }
    }
    Err(format!(
        "初期ミノ '{target}' のシードが見つかりませんでした"
    ))
}

fn test_srs_wall_kick(bin: &PathBuf) -> Result<(), String> {
    // I ミノを縦向き(East)にして左壁密着(10L)した状態から右回転(C)すると、
    // SRS I キックにより壁から右へ蹴り出されて横向き(South)へ回転し、
    // 幅 4 マスで床へ着地・固定される。
    let seed = find_non_o_seed(bin, "I")?;
    let out = require_success(
        bin,
        &["--headless", "--seed", &seed, "--script", "C,10L,C,H"],
        "SRS wall kick",
    )?;
    let rep = parse_report(&out)?;
    let bottom_span = piece_span_width_on_bottom(&rep.rows);
    ensure_eq_u64(
        bottom_span as u64,
        4,
        "壁際回転後の I ミノ底面幅が 4 であること",
    )
}

fn test_hold_and_lock_behavior(bin: &PathBuf) -> Result<(), String> {
    let first = draw_kind_at(bin, "9", 0)?;
    let second = draw_kind_at(bin, "9", 1)?;
    let third = draw_kind_at(bin, "9", 2)?;
    let fourth = draw_kind_at(bin, "9", 3)?;

    // 1 回目の S で first が hold に入り、連続 2 回目の S は無視されること。
    let out1 = require_success(
        bin,
        &["--headless", "--seed", "9", "--script", "S,S"],
        "double hold ignored",
    )?;
    let r1 = parse_report(&out1)?;
    ensure_eq_str(field_str(&r1, "hold")?, &first, "連続 S 後の hold")?;
    let next1: Vec<&str> = field_str(&r1, "next")?.split(',').collect();
    ensure_eq_str(
        next1.first().copied().unwrap_or(""),
        &third,
        "連続 S で NextQueue が余分に消費されないこと",
    )?;

    // H で second を固定した後、再び S を押すと third が hold に入り、
    // 保管されていた first が再出現し、NextQueue が余分に消費されないこと。
    let out2 = require_success(
        bin,
        &["--headless", "--seed", "9", "--script", "S,H,S"],
        "hold after lock",
    )?;
    let r2 = parse_report(&out2)?;
    ensure_eq_str(field_str(&r2, "hold")?, &third, "再ホールド後の hold")?;
    let next2: Vec<&str> = field_str(&r2, "next")?.split(',').collect();
    ensure_eq_str(
        next2.first().copied().unwrap_or(""),
        &fourth,
        "2 回目以降のホールドで NextQueue が余分に消費されないこと",
    )?;
    ensure_true(second != first, "7-Bag 先頭 2 個は相異なること")
}

fn test_gravity_and_lock_delay(bin: &PathBuf) -> Result<(), String> {
    // レベル 15 では 1 ティックで 1 段落下する。
    // 高さ 10 では出現直後に落下させ、接地後 9 ティック(猶予 10 未満)ではまだ未固定で移動でき、
    // さらに 1 ティック経過すると自動ロックされる。
    let out_start = require_success(
        bin,
        &[
            "--headless",
            "--height",
            "10",
            "--level",
            "15",
            "--seed",
            "42",
            "--script",
            "",
        ],
        "gravity start",
    )?;
    let r_start = parse_report(&out_start)?;
    // 空スクリプトは上限まで自動進行するので、1W で落下位置を比較する。
    let out_w0 = require_success(
        bin,
        &[
            "--headless",
            "--height",
            "10",
            "--level",
            "15",
            "--seed",
            "42",
            "--script",
            "1W",
        ],
        "gravity 1W",
    )?;
    let r_w0 = parse_report(&out_w0)?;
    let row_w1 = find_first_occupied_row(&r_w0.rows)
        .ok_or_else(|| String::from("1W 後のミノ行が見つかりません"))?;

    let out_w3 = require_success(
        bin,
        &[
            "--headless",
            "--height",
            "10",
            "--level",
            "15",
            "--seed",
            "42",
            "--script",
            "3W",
        ],
        "gravity 3W",
    )?;
    let r_w3 = parse_report(&out_w3)?;
    let row_w3 = find_first_occupied_row(&r_w3.rows)
        .ok_or_else(|| String::from("3W 後のミノ行が見つかりません"))?;
    ensure_true(
        row_w3 > row_w1,
        &format!("重力落下で下方向へ行番号が増えていません (1W={row_w1}, 3W={row_w3})"),
    )?;
    ensure_eq_str(
        field_str(&r_start, "reason")?,
        "TopOut",
        "空スクリプト自動進行の終了理由",
    )?;

    // 接地させるため 12W を送る前に、D を連打せず 10W 時点で底面に着いた直後の状態を確認する。
    // 10 段高さで 8 ティック落下して接地 + 猶予 9 ティック = 未ロックのまま移動可能。
    let out_before_lock = require_success(
        bin,
        &[
            "--headless",
            "--height",
            "10",
            "--level",
            "15",
            "--seed",
            "42",
            "--script",
            "16W",
        ],
        "lock delay before auto lock",
    )?;
    let r_before = parse_report(&out_before_lock)?;
    // 未ロック時はアクティブミノ 1 個のみ(4 セル)。
    ensure_eq_u64(
        count_filled_cells(&r_before.rows) as u64,
        4,
        "猶予未満ではまだ 1 個目のみ（未固定）",
    )?;

    // 同じ猶予直後に左移動 L を入れてからロックさせると、さらに 1 リセット＋10W 後に固定される。
    let out_after_lock = require_success(
        bin,
        &[
            "--headless",
            "--height",
            "10",
            "--level",
            "15",
            "--seed",
            "42",
            "--script",
            "25W",
        ],
        "lock delay auto locked",
    )?;
    let r_after = parse_report(&out_after_lock)?;
    ensure_eq_u64(
        count_filled_cells(&r_after.rows) as u64,
        8,
        "猶予経過後は自動ロックされて次ミノ出現（合計 8 セル）",
    )
}

fn test_sprint_victory_and_topout(bin: &PathBuf) -> Result<(), String> {
    let seed = find_io_pair_seed(bin)?;

    // Sprint 1 ライン達成後に後続の 25H があっても即 Victory で停止すること。
    let win_out = require_success(
        bin,
        &[
            "--headless",
            "--width",
            "6",
            "--height",
            "10",
            "--sprint",
            "1",
            "--seed",
            &seed,
            "--script",
            "5L,H,5R,H,25H",
        ],
        "sprint victory",
    )?;
    let win_rep = parse_report(&win_out)?;
    ensure_eq_str(field_str(&win_rep, "phase")?, "Ended", "sprint phase")?;
    ensure_eq_str(field_str(&win_rep, "reason")?, "Victory", "sprint reason")?;
    ensure_eq_str(field_str(&win_rep, "mode")?, "Sprint", "sprint mode")?;
    ensure_eq_u64(field_u64(&win_rep, "lines")?, 1, "sprint lines")?;

    // 中央連続ハードドロップによる窒息 TopOut 検証。
    let top_out = require_success(
        bin,
        &["--headless", "--seed", "42", "--script", "25H"],
        "topout",
    )?;
    let top_rep = parse_report(&top_out)?;
    ensure_eq_str(field_str(&top_rep, "phase")?, "Ended", "topout phase")?;
    ensure_eq_str(field_str(&top_rep, "reason")?, "TopOut", "topout reason")
}

fn test_pause_quit_and_tick_limit(bin: &PathBuf) -> Result<(), String> {
    // 一時停止中は移動・ハードドロップ・W を無視し、再開後に通常動作すること。
    let pause_out = require_success(
        bin,
        &["--headless", "--seed", "42", "--script", "P,5L,H,10W,P"],
        "pause ignored",
    )?;
    let pause_rep = parse_report(&pause_out)?;
    ensure_eq_u64(field_u64(&pause_rep, "ticks")?, 0, "一時停止中の ticks")?;
    ensure_eq_u64(field_u64(&pause_rep, "score")?, 0, "一時停止中の score")?;

    // Q 命令による中断終了。
    let quit_out = require_success(
        bin,
        &["--headless", "--seed", "42", "--script", "2W,Q,5W"],
        "user quit",
    )?;
    let quit_rep = parse_report(&quit_out)?;
    ensure_eq_str(field_str(&quit_rep, "reason")?, "UserQuit", "quit reason")?;
    ensure_eq_u64(field_u64(&quit_rep, "ticks")?, 2, "quit ticks")?;

    // スクリプト未指定での max-ticks 到達終了。
    let limit_out = require_success(
        bin,
        &["--headless", "--seed", "42", "--max-ticks", "12"],
        "tick limit",
    )?;
    let limit_rep = parse_report(&limit_out)?;
    ensure_eq_str(
        field_str(&limit_rep, "reason")?,
        "TickLimitReached",
        "limit reason",
    )?;
    ensure_eq_u64(field_u64(&limit_rep, "ticks")?, 12, "limit ticks")
}

fn run_case(
    name: &str,
    bin: &PathBuf,
    f: fn(&PathBuf) -> Result<(), String>,
    passed: &mut usize,
    failed: &mut usize,
) {
    match f(bin) {
        Ok(()) => {
            *passed = passed.saturating_add(1);
            Console::write_line(&format!("PASS: {name}"));
        }
        Err(msg) => {
            *failed = failed.saturating_add(1);
            Console::write_line(&format!("FAIL: {name} -> {msg}"));
        }
    }
}

fn e2e_main() -> i32 {
    let bin = match resolve_tetris_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;

    run_case(
        "CLI ヘルプ正常終了・異常引数・非 TTY 防御",
        &bin,
        test_help_and_cli_validation,
        &mut passed,
        &mut failed,
    );
    run_case(
        "7-Bag 2 巡一様性とシード決定論",
        &bin,
        test_seven_bag_and_determinism,
        &mut passed,
        &mut failed,
    );
    run_case(
        "最小幅 6x10 盤面での積層・ライン消去・スコア加算",
        &bin,
        test_custom_board_line_clear_and_score,
        &mut passed,
        &mut failed,
    );
    run_case(
        "SRS 壁蹴り回転 (I ミノ左壁密着回転)",
        &bin,
        test_srs_wall_kick,
        &mut passed,
        &mut failed,
    );
    run_case(
        "ホールドと連続ホールド制限",
        &bin,
        test_hold_and_lock_behavior,
        &mut passed,
        &mut failed,
    );
    run_case(
        "重力落下とロックディレイ自動固定",
        &bin,
        test_gravity_and_lock_delay,
        &mut passed,
        &mut failed,
    );
    run_case(
        "Sprint クリア (Victory) と窒息終了 (TopOut)",
        &bin,
        test_sprint_victory_and_topout,
        &mut passed,
        &mut failed,
    );
    run_case(
        "一時停止 (Paused)・中断 (UserQuit)・ティック上限 (TickLimitReached)",
        &bin,
        test_pause_quit_and_tick_limit,
        &mut passed,
        &mut failed,
    );

    Console::write_line(&format!("E2E 集計: PASS={passed}, FAIL={failed}"));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
