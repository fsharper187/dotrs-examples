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

const BIN_ENV_VAR: &str = "DOTRS_SNAKE_BIN";
const EXE_NAME_WIN: &str = "dotrs-snake.exe";
const EXE_NAME_UNIX: &str = "dotrs-snake";
const HAMILTON_CYCLE_6X6: &str = "2R,U,4L,U,4R,U,5L,5D,5R,U,4L,U,2R";
const HAMILTON_LOOPS_SELF_COLLISION: usize = 5;
const HAMILTON_LOOPS_VICTORY: usize = 35;

fn resolve_snake_binary() -> Result<PathBuf, String> {
    if let Some(val) = Environment::get_var(BIN_ENV_VAR)
        && !val.is_empty()
    {
        return Ok(PathBuf::from(val));
    }
    if let Some(val) = option_env!("CARGO_BIN_EXE_dotrs-snake")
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
        "dotrs-snake 実行バイナリのパスを解決できませんでした",
    ))
}

fn run_snake(bin: &PathBuf, args: &[&str]) -> Result<ProcessOutput, String> {
    let mut psi = ProcessStartInfo::new(bin.as_str())
        .stdin(Stdio::Null)
        .stdout(Stdio::Piped)
        .stderr(Stdio::Piped)
        .create_no_window(true);
    for arg in args {
        psi = psi.arg(*arg);
    }
    psi.output()
        .map_err(|err| format!("dotrs-snake の起動に失敗しました: {err}"))
}

fn ensure_true(cond: bool, msg: &str) -> Result<(), String> {
    if cond { Ok(()) } else { Err(String::from(msg)) }
}

fn ensure_eq_str(actual: &str, expected: &str, label: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label}: 値が一致しません (expected='{expected}', actual='{actual}')"
        ))
    }
}

fn ensure_eq_u64(actual: u64, expected: u64, label: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label}: 値が一致しません (expected={expected}, actual={actual})"
        ))
    }
}

struct ParsedReport<'a> {
    fields: BTreeMap<&'a str, &'a str>,
    board_rows: Vec<&'a str>,
}

fn parse_report(stdout: &str) -> Result<ParsedReport<'_>, String> {
    let mut fields = BTreeMap::new();
    let mut board_rows = Vec::new();
    let mut in_board = false;

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end_matches('\r');
        if !in_board {
            if line.starts_with('+') {
                in_board = true;
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                fields.insert(k, v);
            } else if !line.is_empty() {
                return Err(format!("不正なサマリ行を検出しました: '{line}'"));
            }
        } else if line.starts_with('|') && line.ends_with('|') {
            if let Some(inner) = line.strip_prefix('|').and_then(|s| s.strip_suffix('|')) {
                board_rows.push(inner);
            }
        } else if line.starts_with('+') {
            break;
        }
    }

    ensure_true(!fields.is_empty(), "ヘッドレスサマリが空です")?;
    ensure_true(!board_rows.is_empty(), "最終盤面の行が取得できませんでした")?;
    Ok(ParsedReport { fields, board_rows })
}

fn field_str<'a>(report: &'a ParsedReport<'a>, key: &str) -> Result<&'a str, String> {
    report
        .fields
        .get(key)
        .copied()
        .ok_or_else(|| format!("出力にキー '{key}' が含まれていません"))
}

fn field_u64(report: &ParsedReport<'_>, key: &str) -> Result<u64, String> {
    let raw = field_str(report, key)?;
    raw.parse::<u64>()
        .map_err(|_| format!("キー '{key}' の数値解析に失敗しました: '{raw}'"))
}

fn find_char_pos(rows: &[&str], target: char) -> Option<(usize, usize)> {
    for (r_idx, row) in rows.iter().enumerate() {
        for (c_idx, ch) in row.chars().enumerate() {
            if ch == target {
                return Some((c_idx, r_idx));
            }
        }
    }
    None
}

fn count_char(rows: &[&str], target: char) -> usize {
    let mut total = 0usize;
    for row in rows {
        for ch in row.chars() {
            if ch == target {
                total = total.saturating_add(1);
            }
        }
    }
    total
}

fn repeat_script(unit: &str, count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        if i > 0 {
            out.push(',');
        }
        out.push_str(unit);
    }
    out
}

fn require_success(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<String, String> {
    let out = run_snake(bin, args)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() != 0 {
        return Err(format!(
            "{ctx}: 終了コードが非 0 です (actual={})\nstdout: {}\nstderr: {}",
            out.exit_code(),
            stdout.trim(),
            stderr.trim()
        ));
    }
    Ok(String::from(stdout.as_ref()))
}

fn require_failure(bin: &PathBuf, args: &[&str], ctx: &str) -> Result<(), String> {
    let out = run_snake(bin, args)?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.exit_code() == 0 {
        return Err(format!("{ctx}: 不正引数なのに終了コード 0 を返しました"));
    }
    ensure_true(
        !stderr.trim().is_empty(),
        &format!("{ctx}: 標準エラー出力が空です"),
    )
}

fn test_help_and_cli_validation(bin: &PathBuf) -> Result<(), String> {
    let help_long = require_success(bin, &["--help"], "--help")?;
    ensure_true(
        help_long.contains("使い方:") && help_long.contains("--headless"),
        "--help 出力に必須案内が含まれていません",
    )?;
    let help_short = require_success(bin, &["-h"], "-h")?;
    ensure_true(
        help_short.contains("--script"),
        "-h 出力に --script が含まれていません",
    )?;

    require_failure(bin, &["--width", "3"], "--width 範囲外(下限)")?;
    require_failure(bin, &["--width", "61"], "--width 範囲外(上限)")?;
    require_failure(bin, &["--height", "99"], "--height 範囲外")?;
    require_failure(bin, &["--max-ticks", "0"], "--max-ticks 範囲外")?;
    require_failure(bin, &["--script", "9X"], "--script 不正文字")?;
    require_failure(bin, &["--script", "0R"], "--script 反復 0")?;
    require_failure(bin, &["--script", ""], "--script 空文字列")?;
    require_failure(bin, &["--width"], "--width 値欠落")?;
    require_failure(bin, &["--unknown"], "未知フラグ")?;
    Ok(())
}

fn test_solid_wall_collision_deterministic(bin: &PathBuf) -> Result<(), String> {
    let args = [
        "--headless",
        "--width",
        "6",
        "--height",
        "6",
        "--seed",
        "42",
        "--script",
        "3R",
    ];
    let first = require_success(bin, &args, "wall_collision #1")?;
    let second = require_success(bin, &args, "wall_collision #2")?;
    ensure_eq_str(&first, &second, "決定論出力一致")?;

    let rep = parse_report(&first)?;
    ensure_eq_str(field_str(&rep, "phase")?, "ended", "phase")?;
    ensure_eq_str(field_str(&rep, "reason")?, "wall_collision", "reason")?;
    ensure_eq_u64(field_u64(&rep, "ticks")?, 3, "ticks")?;
    ensure_eq_u64(field_u64(&rep, "length")?, 3, "length")?;
    ensure_eq_str(field_str(&rep, "board")?, "6x6", "board")?;
    ensure_eq_str(field_str(&rep, "wall")?, "solid", "wall")?;
    Ok(())
}

fn test_wrap_and_script_completed(bin: &PathBuf) -> Result<(), String> {
    let args = [
        "--headless",
        "--width",
        "6",
        "--height",
        "6",
        "--seed",
        "42",
        "--wrap",
        "--script",
        "3R",
    ];
    let stdout = require_success(bin, &args, "wrap")?;
    let rep = parse_report(&stdout)?;
    ensure_eq_str(field_str(&rep, "phase")?, "ended", "phase")?;
    ensure_eq_str(field_str(&rep, "reason")?, "script_completed", "reason")?;
    ensure_eq_u64(field_u64(&rep, "ticks")?, 3, "ticks")?;
    ensure_eq_str(field_str(&rep, "wall")?, "wrap", "wall")?;
    let head = find_char_pos(&rep.board_rows, '@')
        .ok_or_else(|| String::from("盤面内に頭 '@' が見つかりません"))?;
    ensure_true(
        head == (0, 3),
        &format!("ワープ後の頭座標が (0, 3) ではありません: {:?}", head),
    )
}

fn test_ignore_reverse_turn(bin: &PathBuf) -> Result<(), String> {
    let args = [
        "--headless",
        "--width",
        "8",
        "--height",
        "6",
        "--seed",
        "42",
        "--script",
        "L",
    ];
    let stdout = require_success(bin, &args, "reverse turn ignored")?;
    let rep = parse_report(&stdout)?;
    ensure_eq_str(field_str(&rep, "phase")?, "ended", "phase")?;
    ensure_eq_str(field_str(&rep, "reason")?, "script_completed", "reason")?;
    ensure_eq_u64(field_u64(&rep, "ticks")?, 1, "ticks")?;
    let head = find_char_pos(&rep.board_rows, '@')
        .ok_or_else(|| String::from("盤面内に頭 '@' が見つかりません"))?;
    ensure_true(
        head == (5, 3),
        &format!("逆走無視後の頭座標が (5, 3) ではありません: {:?}", head),
    )
}

fn test_growth_speedup_and_self_collision(bin: &PathBuf) -> Result<(), String> {
    let mut script = repeat_script(HAMILTON_CYCLE_6X6, HAMILTON_LOOPS_SELF_COLLISION);
    script.push_str(",U,L,D");
    let args = [
        "--headless",
        "--width",
        "6",
        "--height",
        "6",
        "--seed",
        "42",
        "--max-ticks",
        "1000",
        "--script",
        &script,
    ];
    let stdout = require_success(bin, &args, "self_collision")?;
    let rep = parse_report(&stdout)?;
    let apples = field_u64(&rep, "apples")?;
    let length = field_u64(&rep, "length")?;
    let score = field_u64(&rep, "score")?;
    let speed_level = field_u64(&rep, "speed_level")?;
    let interval_ms = field_u64(&rep, "interval_ms")?;

    ensure_eq_str(field_str(&rep, "phase")?, "ended", "phase")?;
    ensure_eq_str(field_str(&rep, "reason")?, "self_collision", "reason")?;
    ensure_true(apples >= 3, &format!("捕食数が不足しています: {apples}"))?;
    ensure_true(length >= 5, &format!("長さが不足しています: {length}"))?;
    ensure_eq_u64(length, apples.saturating_add(3), "length == apples + 3")?;
    ensure_eq_u64(score, apples.saturating_mul(10), "score == apples * 10")?;
    ensure_true(
        speed_level >= 2,
        &format!("速度段階が上昇していません: {speed_level}"),
    )?;
    ensure_true(
        interval_ms < 140,
        &format!("ティック間隔が短縮されていません: {interval_ms}"),
    )
}

fn test_hamilton_full_board_victory(bin: &PathBuf) -> Result<(), String> {
    let script = repeat_script(HAMILTON_CYCLE_6X6, HAMILTON_LOOPS_VICTORY);
    let args = [
        "--headless",
        "--width",
        "6",
        "--height",
        "6",
        "--seed",
        "42",
        "--max-ticks",
        "2000",
        "--script",
        &script,
    ];
    let stdout = require_success(bin, &args, "victory")?;
    let rep = parse_report(&stdout)?;
    ensure_eq_str(field_str(&rep, "phase")?, "ended", "phase")?;
    ensure_eq_str(field_str(&rep, "reason")?, "victory", "reason")?;
    ensure_eq_u64(field_u64(&rep, "apples")?, 33, "apples")?;
    ensure_eq_u64(field_u64(&rep, "length")?, 36, "length")?;
    ensure_eq_u64(field_u64(&rep, "score")?, 330, "score")?;
    ensure_eq_u64(count_char(&rep.board_rows, '@') as u64, 1, "head count")?;
    ensure_eq_u64(count_char(&rep.board_rows, 'o') as u64, 35, "body count")
}

fn test_tick_limit_and_user_quit(bin: &PathBuf) -> Result<(), String> {
    let limit_stdout = require_success(
        bin,
        &[
            "--headless",
            "--width",
            "6",
            "--height",
            "6",
            "--seed",
            "42",
            "--wrap",
            "--max-ticks",
            "7",
        ],
        "tick_limit_reached",
    )?;
    let limit_rep = parse_report(&limit_stdout)?;
    ensure_eq_str(
        field_str(&limit_rep, "reason")?,
        "tick_limit_reached",
        "tick_limit reason",
    )?;
    ensure_eq_u64(field_u64(&limit_rep, "ticks")?, 7, "tick_limit ticks")?;

    let quit_stdout = require_success(
        bin,
        &[
            "--headless",
            "--width",
            "6",
            "--height",
            "6",
            "--seed",
            "42",
            "--script",
            "2R,Q,2R",
        ],
        "user_quit",
    )?;
    let quit_rep = parse_report(&quit_stdout)?;
    ensure_eq_str(
        field_str(&quit_rep, "reason")?,
        "user_quit",
        "user_quit reason",
    )?;
    ensure_eq_u64(field_u64(&quit_rep, "ticks")?, 2, "user_quit ticks")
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
    let bin = match resolve_snake_binary() {
        Ok(p) => p,
        Err(msg) => {
            Console::write_line(&format!("FAIL: バイナリ解決 -> {msg}"));
            return 1;
        }
    };

    let mut passed = 0usize;
    let mut failed = 0usize;

    run_case(
        "CLI ヘルプ正常終了および不正引数バリデーション",
        &bin,
        test_help_and_cli_validation,
        &mut passed,
        &mut failed,
    );
    run_case(
        "決定論的な直進・右壁衝突 (wall_collision)",
        &bin,
        test_solid_wall_collision_deterministic,
        &mut passed,
        &mut failed,
    );
    run_case(
        "外周ワープとスクリプト完了停止 (wrap / script_completed)",
        &bin,
        test_wrap_and_script_completed,
        &mut passed,
        &mut failed,
    );
    run_case(
        "180 度逆走入力の無視と正常進行",
        &bin,
        test_ignore_reverse_turn,
        &mut passed,
        &mut failed,
    );
    run_case(
        "捕食・スコア加算・速度段階上昇および自己衝突 (self_collision)",
        &bin,
        test_growth_speedup_and_self_collision,
        &mut passed,
        &mut failed,
    );
    run_case(
        "最小盤面 6x6 ハミルトン閉路 全マス到達クリア (victory)",
        &bin,
        test_hamilton_full_board_victory,
        &mut passed,
        &mut failed,
    );
    run_case(
        "最大ティック上限停止 (tick_limit_reached) と中断 (user_quit)",
        &bin,
        test_tick_limit_and_user_quit,
        &mut passed,
        &mut failed,
    );

    Console::write_line(&format!("E2E 集計: PASS={passed}, FAIL={failed}"));
    if failed > 0 { 1 } else { 0 }
}

dotrs::entry!(e2e_main);
