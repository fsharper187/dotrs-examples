#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod chain;
mod cli;
mod codec;
mod crypto;
mod demo;
mod domain;
mod ledger;
mod node;
mod storage;
mod tx;
mod wallet;
mod wire;

use alloc::format;
use alloc::string::String;
use dotrs::System::{Console, Environment};

use crate::chain::ChainConfig;
use crate::cli::{CliCommand, help_text, parse_cli};
use crate::crypto::{KeyPair, hash_to_hex};
use crate::demo::run_demo_async;
use crate::domain::{ChainId, CoinError, CoinResult, DifficultyBits, NetworkProfile};
use crate::node::run_node_server_async;
use crate::storage::{load_chain_bundle, save_chain_bundle};
use crate::tx::WitnessedTx;
use crate::wallet::WalletVault;
use crate::wire::{WireMessage, exchange_async};

async fn run_command_async(cmd: CliCommand) -> CoinResult<()> {
    match cmd {
        CliCommand::Help => {
            Console::write(help_text());
            Ok(())
        }
        CliCommand::Keygen {
            out,
            passphrase,
            scheme,
        } => {
            let kp = KeyPair::generate(scheme)?;
            WalletVault::save_to_file(&out.as_path(), &kp, &passphrase)?;
            Console::write_line(&format!("scheme={}", kp.scheme().as_str()));
            Console::write_line(&format!("address={}", kp.address().format_dc1()));
            Console::write_line(&format!("wallet={}", out.as_str()));
            Ok(())
        }
        CliCommand::Node {
            listen,
            network,
            chain_id,
            difficulty,
            storage,
            data_dir,
            peers,
            checkpoints,
        } => {
            let cfg = match network {
                NetworkProfile::Mainnet => ChainConfig::mainnet(checkpoints),
                NetworkProfile::Devnet => ChainConfig::devnet(
                    chain_id.unwrap_or(ChainId::DEVNET_DEFAULT),
                    difficulty.unwrap_or(DifficultyBits::DEVNET_DEFAULT),
                    checkpoints,
                ),
            };
            run_node_server_async(listen, cfg, storage, data_dir, peers).await
        }
        CliCommand::Mine { rpc, miner, blocks } => {
            match exchange_async(rpc, &WireMessage::RpcMine { miner, blocks }).await? {
                WireMessage::RpcMineResp {
                    mined,
                    height,
                    tip_hash,
                    state_root,
                    miner_balance,
                } => {
                    Console::write_line(&format!("mined={mined}"));
                    Console::write_line(&format!("height={}", height.as_u64()));
                    Console::write_line(&format!("tip={}", hash_to_hex(tip_hash.as_bytes())));
                    Console::write_line(&format!(
                        "state_root={}",
                        hash_to_hex(state_root.as_bytes())
                    ));
                    Console::write_line(&format!("miner_balance={}", miner_balance.as_u64()));
                    Ok(())
                }
                WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
                _ => Err(CoinError::NetworkError(String::from("不正な mine 応答"))),
            }
        }
        CliCommand::Send {
            rpc,
            wallet,
            passphrase,
            to,
            amount,
            fee,
            nonce,
        } => {
            let kp = WalletVault::load_from_file(&wallet.as_path(), &passphrase)?;
            let from = kp.address();
            let (chain_id, auto_nonce) =
                match exchange_async(rpc, &WireMessage::RpcGetAccountNonce { address: from })
                    .await?
                {
                    WireMessage::RpcAccountNonceResp { chain_id, nonce } => (chain_id, nonce),
                    WireMessage::RpcError { message } => return Err(CoinError::NodeError(message)),
                    _ => return Err(CoinError::NetworkError(String::from("不正な nonce 応答"))),
                };
            let use_nonce = nonce.unwrap_or(auto_nonce);
            let wtx = WitnessedTx::sign_transfer(&kp, chain_id, to, amount, fee, use_nonce)?;
            match exchange_async(rpc, &WireMessage::RpcSubmitTx { wtx }).await? {
                WireMessage::RpcSubmitTxResp { txid, wtxid } => {
                    Console::write_line(&format!("txid={}", hash_to_hex(txid.as_bytes())));
                    Console::write_line(&format!("wtxid={}", hash_to_hex(wtxid.as_bytes())));
                    Console::write_line(&format!("from={}", from.format_dc1()));
                    Console::write_line(&format!("to={}", to.format_dc1()));
                    Console::write_line(&format!("amount={}", amount.as_u64()));
                    Console::write_line(&format!("fee={}", fee.as_u64()));
                    Console::write_line(&format!("nonce={}", use_nonce.as_u64()));
                    Ok(())
                }
                WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
                _ => Err(CoinError::NetworkError(String::from("不正な send 応答"))),
            }
        }
        CliCommand::Status { rpc, address } => {
            match exchange_async(rpc, &WireMessage::RpcGetStatus { address }).await? {
                WireMessage::RpcStatusResp(info) => {
                    Console::write_line(&format!("network={}", info.network.as_str()));
                    Console::write_line(&format!("chain_id={}", info.chain_id.as_u32()));
                    Console::write_line(&format!("height={}", info.height.as_u64()));
                    Console::write_line(&format!("tip={}", hash_to_hex(info.tip_hash.as_bytes())));
                    Console::write_line(&format!(
                        "state_root={}",
                        hash_to_hex(info.state_root.as_bytes())
                    ));
                    Console::write_line(&format!("difficulty={}", info.difficulty.as_u8()));
                    Console::write_line(&format!("work={}", info.cumulative_work.as_u128()));
                    Console::write_line(&format!("mempool={}", info.mempool_len));
                    Console::write_line(&format!("peers={}", info.peer_count));
                    if let Some((addr, bal, nonce)) = info.account_query {
                        Console::write_line(&format!("address={}", addr.format_dc1()));
                        Console::write_line(&format!("balance={}", bal.as_u64()));
                        Console::write_line(&format!("balance_coin={}", bal.format_coin()));
                        Console::write_line(&format!("nonce={}", nonce.as_u64()));
                    }
                    Ok(())
                }
                WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
                _ => Err(CoinError::NetworkError(String::from("不正な status 応答"))),
            }
        }
        CliCommand::Chain { rpc } => match exchange_async(rpc, &WireMessage::RpcGetChain).await? {
            WireMessage::RpcChainResp { summaries } => {
                for s in summaries {
                    Console::write_line(&format!(
                        "block height={} hash={} prev={} txs={} diff={} ts={} state_root={}",
                        s.height.as_u64(),
                        hash_to_hex(s.hash.as_bytes()),
                        hash_to_hex(s.prev_hash.as_bytes()),
                        s.tx_count,
                        s.difficulty.as_u8(),
                        s.timestamp_ms.as_u64(),
                        hash_to_hex(s.state_root.as_bytes())
                    ));
                }
                Ok(())
            }
            WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
            _ => Err(CoinError::NetworkError(String::from("不正な chain 応答"))),
        },
        CliCommand::AddPeer { rpc, peer } => {
            match exchange_async(rpc, &WireMessage::RpcAddPeer { peer_addr: peer }).await? {
                WireMessage::RpcAddPeerResp {
                    peer_addr,
                    height,
                    tip_hash,
                } => {
                    Console::write_line(&format!("peer_added={peer_addr}"));
                    Console::write_line(&format!("height={}", height.as_u64()));
                    Console::write_line(&format!("tip={}", hash_to_hex(tip_hash.as_bytes())));
                    Ok(())
                }
                WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
                _ => Err(CoinError::NetworkError(String::from(
                    "不正な add-peer 応答",
                ))),
            }
        }
        CliCommand::ExportChain { rpc, out } => {
            match exchange_async(rpc, &WireMessage::RpcExportChain).await? {
                WireMessage::RpcExportChainResp { chain_id, blocks } => {
                    let count = blocks.len();
                    let tip = blocks
                        .last()
                        .map(|b| hash_to_hex(b.block_hash().as_bytes()))
                        .unwrap_or_default();
                    save_chain_bundle(&out.as_path(), chain_id, &blocks)?;
                    Console::write_line(&format!("exported_blocks={count}"));
                    Console::write_line(&format!("tip={tip}"));
                    Console::write_line(&format!("file={}", out.as_str()));
                    Ok(())
                }
                WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
                _ => Err(CoinError::NetworkError(String::from(
                    "不正な export-chain 応答",
                ))),
            }
        }
        CliCommand::ImportChain { rpc, input } => {
            let (_bundle_cid, blocks) = load_chain_bundle(&input.as_path())?;
            match exchange_async(rpc, &WireMessage::RpcImportChain { blocks }).await? {
                WireMessage::RpcImportChainResp {
                    height,
                    tip_hash,
                    state_root,
                } => {
                    Console::write_line(&format!("imported_height={}", height.as_u64()));
                    Console::write_line(&format!("tip={}", hash_to_hex(tip_hash.as_bytes())));
                    Console::write_line(&format!(
                        "state_root={}",
                        hash_to_hex(state_root.as_bytes())
                    ));
                    Ok(())
                }
                WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
                _ => Err(CoinError::NetworkError(String::from(
                    "不正な import-chain 応答",
                ))),
            }
        }
        CliCommand::Stop { rpc } => match exchange_async(rpc, &WireMessage::RpcShutdown).await? {
            WireMessage::RpcShutdownResp => {
                Console::write_line("stopped=true");
                Ok(())
            }
            WireMessage::RpcError { message } => Err(CoinError::NodeError(message)),
            _ => Err(CoinError::NetworkError(String::from("不正な stop 応答"))),
        },
        CliCommand::Demo { difficulty } => run_demo_async(difficulty).await,
    }
}

async fn app_main_async() -> i32 {
    let raw_args: alloc::vec::Vec<String> = Environment::args().into_iter().skip(1).collect();
    let cmd = match parse_cli(&raw_args) {
        Ok(c) => c,
        Err(err) => {
            Console::write_error_line(&format!("エラー: {err}"));
            return 1;
        }
    };
    match run_command_async(cmd).await {
        Ok(()) => 0,
        Err(err) => {
            Console::write_error_line(&format!("エラー: {err}"));
            1
        }
    }
}

dotrs::async_entry!(app_main_async);
