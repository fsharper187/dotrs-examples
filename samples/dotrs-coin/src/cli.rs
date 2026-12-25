use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::SocketAddr;
use dotrs::System::IO::PathBuf;

use crate::crypto::{Address, parse_hash32_hex};
use crate::domain::{
    Amount, BlockHash, BlockHeight, ChainId, Checkpoint, CoinError, CoinResult, DifficultyBits,
    Fee, NetworkProfile, SignatureScheme, StorageMode, WireQuota,
};

/// 解析済み CLI サブコマンドです。
pub enum CliCommand {
    Help,
    Keygen {
        out: PathBuf,
        passphrase: String,
        scheme: SignatureScheme,
    },
    Node {
        listen: SocketAddr,
        network: NetworkProfile,
        chain_id: Option<ChainId>,
        difficulty: Option<DifficultyBits>,
        storage: StorageMode,
        data_dir: Option<PathBuf>,
        peers: Vec<SocketAddr>,
        checkpoints: Vec<Checkpoint>,
    },
    Mine {
        rpc: SocketAddr,
        miner: Address,
        blocks: u32,
    },
    Send {
        rpc: SocketAddr,
        wallet: PathBuf,
        passphrase: String,
        to: Address,
        amount: Amount,
        fee: Fee,
        nonce: Option<crate::domain::AccountNonce>,
    },
    Status {
        rpc: SocketAddr,
        address: Option<Address>,
    },
    Chain {
        rpc: SocketAddr,
    },
    AddPeer {
        rpc: SocketAddr,
        peer: SocketAddr,
    },
    ExportChain {
        rpc: SocketAddr,
        out: PathBuf,
    },
    ImportChain {
        rpc: SocketAddr,
        input: PathBuf,
    },
    Stop {
        rpc: SocketAddr,
    },
    Demo {
        difficulty: DifficultyBits,
    },
}

pub fn help_text() -> &'static str {
    concat!(
        "dotrs-coin - 耐量子ネイティブ P2P ミニブロックチェーン\n\n",
        "使い方:\n",
        "  dotrs-coin --help | -h | help\n",
        "  dotrs-coin keygen --out <FILE> --passphrase <PASS> [--scheme <mldsa44|slhdsa128f|hybrid>]\n",
        "  dotrs-coin node --listen <IP:PORT> [--network <mainnet|devnet>] [--chain-id <N>]\n",
        "                  [--difficulty <0..32>] [--storage <memory|hybrid|snapshot>]\n",
        "                  [--data-dir <DIR>] [--peer <IP:PORT>...] [--checkpoint <H:HASH_HEX>...]\n",
        "  dotrs-coin mine --rpc <IP:PORT> --miner <ADDR> [--blocks <1..10000>]\n",
        "  dotrs-coin send --rpc <IP:PORT> --wallet <FILE> --passphrase <PASS> --to <ADDR>\n",
        "                  --amount <ATOMIC> [--fee <ATOMIC>] [--nonce <N>]\n",
        "  dotrs-coin status --rpc <IP:PORT> [--address <ADDR>]\n",
        "  dotrs-coin chain --rpc <IP:PORT>\n",
        "  dotrs-coin add-peer --rpc <IP:PORT> --peer <IP:PORT>\n",
        "  dotrs-coin export-chain --rpc <IP:PORT> --out <FILE>\n",
        "  dotrs-coin import-chain --rpc <IP:PORT> --in <FILE>\n",
        "  dotrs-coin stop --rpc <IP:PORT>\n",
        "  dotrs-coin demo [--difficulty <0..16>]\n"
    )
}

fn next_value<'a>(args: &mut impl Iterator<Item = &'a str>, flag: &str) -> CoinResult<&'a str> {
    args.next()
        .ok_or_else(|| CoinError::InvalidArgument(format!("{flag} の値が指定されていません")))
}

fn require_arg<T>(val: Option<T>, flag: &str) -> CoinResult<T> {
    val.ok_or_else(|| CoinError::InvalidArgument(format!("必須引数 {flag} が不足しています")))
}

fn parse_socket_addr(raw: &str, flag: &str) -> CoinResult<SocketAddr> {
    raw.parse::<SocketAddr>()
        .map_err(|_| CoinError::InvalidArgument(format!("{flag} の IP:PORT が不正です: {raw}")))
}

fn parse_checkpoint(raw: &str) -> CoinResult<Checkpoint> {
    let (h_str, hash_str) = raw.split_once(':').ok_or_else(|| {
        CoinError::InvalidArgument(format!(
            "--checkpoint は HEIGHT:HASH_HEX 形式で指定してください: {raw}"
        ))
    })?;
    let height_raw = h_str.parse::<u64>().map_err(|_| {
        CoinError::InvalidArgument(format!("--checkpoint の高さが不正です: {h_str}"))
    })?;
    let hash_bytes = parse_hash32_hex(hash_str)?;
    Ok(Checkpoint {
        height: BlockHeight::from_raw(height_raw),
        block_hash: BlockHash::from_bytes(hash_bytes),
    })
}

/// コマンドライン引数（先頭実行ファイル名除外）を厳格に解析します。
pub fn parse_cli(raw_args: &[String]) -> CoinResult<CliCommand> {
    let mut iter = raw_args.iter().map(String::as_str);
    let Some(sub) = iter.next() else {
        return Ok(CliCommand::Help);
    };
    match sub {
        "-h" | "--help" | "help" => Ok(CliCommand::Help),
        "keygen" => parse_keygen(&mut iter),
        "node" => parse_node(&mut iter),
        "mine" => parse_mine(&mut iter),
        "send" => parse_send(&mut iter),
        "status" => parse_status(&mut iter),
        "chain" => parse_chain(&mut iter),
        "add-peer" => parse_add_peer(&mut iter),
        "export-chain" => parse_export_chain(&mut iter),
        "import-chain" => parse_import_chain(&mut iter),
        "stop" => parse_stop(&mut iter),
        "demo" => parse_demo(&mut iter),
        _ => Err(CoinError::InvalidArgument(format!(
            "未知のサブコマンドです: {sub}（--help で一覧を確認してください）"
        ))),
    }
}

fn parse_keygen<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut out = None;
    let mut passphrase = None;
    let mut scheme = SignatureScheme::MlDsa44;
    while let Some(flag) = iter.next() {
        match flag {
            "--out" => out = Some(PathBuf::from(next_value(iter, flag)?)),
            "--passphrase" => passphrase = Some(String::from(next_value(iter, flag)?)),
            "--scheme" => scheme = SignatureScheme::parse(next_value(iter, flag)?)?,
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "keygen の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Keygen {
        out: require_arg(out, "--out")?,
        passphrase: require_arg(passphrase, "--passphrase")?,
        scheme,
    })
}

fn parse_node<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut listen = None;
    let mut network = NetworkProfile::Mainnet;
    let mut chain_id = None;
    let mut difficulty = None;
    let mut storage = StorageMode::InMemory;
    let mut data_dir = None;
    let mut peers = Vec::new();
    let mut checkpoints = Vec::new();

    while let Some(flag) = iter.next() {
        match flag {
            "--listen" => listen = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--network" => network = NetworkProfile::parse(next_value(iter, flag)?)?,
            "--chain-id" => chain_id = Some(ChainId::parse_devnet(next_value(iter, flag)?)?),
            "--difficulty" => {
                difficulty = Some(DifficultyBits::parse_devnet(next_value(iter, flag)?)?)
            }
            "--storage" => storage = StorageMode::parse(next_value(iter, flag)?)?,
            "--data-dir" => data_dir = Some(PathBuf::from(next_value(iter, flag)?)),
            "--peer" => peers.push(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--checkpoint" => checkpoints.push(parse_checkpoint(next_value(iter, flag)?)?),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "node の未知引数: {flag}"
                )));
            }
        }
    }

    if network == NetworkProfile::Mainnet && difficulty.is_some() {
        return Err(CoinError::InvalidArgument(String::from(
            "mainnet では --difficulty を指定できません（DAA 固定強制）",
        )));
    }
    if network == NetworkProfile::Mainnet && chain_id.is_some() {
        return Err(CoinError::InvalidArgument(String::from(
            "mainnet では --chain-id を変更できません（常に 1）",
        )));
    }
    if matches!(
        storage,
        StorageMode::HybridLog | StorageMode::MemorySnapshot
    ) && data_dir.is_none()
    {
        return Err(CoinError::InvalidArgument(String::from(
            "--storage hybrid / snapshot では --data-dir が必須です",
        )));
    }

    Ok(CliCommand::Node {
        listen: require_arg(listen, "--listen")?,
        network,
        chain_id,
        difficulty,
        storage,
        data_dir,
        peers,
        checkpoints,
    })
}

fn parse_mine<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    let mut miner = None;
    let mut blocks = 1u32;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--miner" => miner = Some(Address::parse(next_value(iter, flag)?)?),
            "--blocks" => {
                let raw = next_value(iter, flag)?;
                let n = raw.parse::<u32>().map_err(|_| {
                    CoinError::InvalidArgument(format!("--blocks の数値が不正です: {raw}"))
                })?;
                if n == 0 || n > WireQuota::MAX_MINE_BLOCKS {
                    return Err(CoinError::InvalidArgument(format!(
                        "--blocks は 1..={} の範囲で指定してください: {n}",
                        WireQuota::MAX_MINE_BLOCKS
                    )));
                }
                blocks = n;
            }
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "mine の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Mine {
        rpc: require_arg(rpc, "--rpc")?,
        miner: require_arg(miner, "--miner")?,
        blocks,
    })
}

fn parse_send<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    let mut wallet = None;
    let mut passphrase = None;
    let mut to = None;
    let mut amount = None;
    let mut fee = Fee::MIN_RELAY_FEE;
    let mut nonce = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--wallet" => wallet = Some(PathBuf::from(next_value(iter, flag)?)),
            "--passphrase" => passphrase = Some(String::from(next_value(iter, flag)?)),
            "--to" => to = Some(Address::parse(next_value(iter, flag)?)?),
            "--amount" => amount = Some(Amount::parse_positive(next_value(iter, flag)?)?),
            "--fee" => fee = Fee::parse_checked(next_value(iter, flag)?)?,
            "--nonce" => nonce = Some(crate::domain::AccountNonce::parse(next_value(iter, flag)?)?),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "send の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Send {
        rpc: require_arg(rpc, "--rpc")?,
        wallet: require_arg(wallet, "--wallet")?,
        passphrase: require_arg(passphrase, "--passphrase")?,
        to: require_arg(to, "--to")?,
        amount: require_arg(amount, "--amount")?,
        fee,
        nonce,
    })
}

fn parse_status<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    let mut address = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--address" => address = Some(Address::parse(next_value(iter, flag)?)?),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "status の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Status {
        rpc: require_arg(rpc, "--rpc")?,
        address,
    })
}

fn parse_chain<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "chain の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Chain {
        rpc: require_arg(rpc, "--rpc")?,
    })
}

fn parse_add_peer<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    let mut peer = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--peer" => peer = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "add-peer の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::AddPeer {
        rpc: require_arg(rpc, "--rpc")?,
        peer: require_arg(peer, "--peer")?,
    })
}

fn parse_export_chain<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    let mut out = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--out" => out = Some(PathBuf::from(next_value(iter, flag)?)),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "export-chain の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::ExportChain {
        rpc: require_arg(rpc, "--rpc")?,
        out: require_arg(out, "--out")?,
    })
}

fn parse_import_chain<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    let mut input = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            "--in" => input = Some(PathBuf::from(next_value(iter, flag)?)),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "import-chain の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::ImportChain {
        rpc: require_arg(rpc, "--rpc")?,
        input: require_arg(input, "--in")?,
    })
}

fn parse_stop<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut rpc = None;
    while let Some(flag) = iter.next() {
        match flag {
            "--rpc" => rpc = Some(parse_socket_addr(next_value(iter, flag)?, flag)?),
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "stop の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Stop {
        rpc: require_arg(rpc, "--rpc")?,
    })
}

fn parse_demo<'a>(iter: &mut impl Iterator<Item = &'a str>) -> CoinResult<CliCommand> {
    let mut difficulty = DifficultyBits::DEMO_DEFAULT;
    while let Some(flag) = iter.next() {
        match flag {
            "--difficulty" => difficulty = DifficultyBits::parse_demo(next_value(iter, flag)?)?,
            _ => {
                return Err(CoinError::InvalidArgument(format!(
                    "demo の未知引数: {flag}"
                )));
            }
        }
    }
    Ok(CliCommand::Demo { difficulty })
}
