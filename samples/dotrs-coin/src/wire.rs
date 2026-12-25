use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::net::SocketAddr;
use dotrs::System::IO::{AsyncRead, AsyncWrite};
use dotrs::System::Net::Sockets::TcpStream;

use crate::chain::Block;
use crate::codec::{BinaryReader, BinaryWriter};
use crate::crypto::Address;
use crate::domain::{
    ADDRESS_RAW_LEN, AccountNonce, Amount, BlockHash, BlockHeight, ChainId, CoinError, CoinResult,
    CumulativeWork, DifficultyBits, HASH_BYTES_LEN, MerkleRoot, NetworkProfile, ProtocolVersion,
    SocketTimeoutProfile, StorageMagic, TimestampMs, TxId, WireQuota, WitnessId,
};
use crate::tx::WitnessedTx;

const TAG_HELLO: u8 = 0x01;
const TAG_HELLO_ACK: u8 = 0x02;
const TAG_GET_BLOCKS: u8 = 0x03;
const TAG_BLOCKS: u8 = 0x04;
const TAG_PUSH_TX: u8 = 0x05;
const TAG_PUSH_BLOCK: u8 = 0x06;
const TAG_P2P_ACK: u8 = 0x07;

const TAG_RPC_GET_STATUS: u8 = 0x80;
const TAG_RPC_STATUS_RESP: u8 = 0x81;
const TAG_RPC_GET_ACCOUNT_NONCE: u8 = 0x82;
const TAG_RPC_ACCOUNT_NONCE_RESP: u8 = 0x83;
const TAG_RPC_SUBMIT_TX: u8 = 0x84;
const TAG_RPC_SUBMIT_TX_RESP: u8 = 0x85;
const TAG_RPC_MINE: u8 = 0x86;
const TAG_RPC_MINE_RESP: u8 = 0x87;
const TAG_RPC_GET_CHAIN: u8 = 0x88;
const TAG_RPC_CHAIN_RESP: u8 = 0x89;
const TAG_RPC_ADD_PEER: u8 = 0x8A;
const TAG_RPC_ADD_PEER_RESP: u8 = 0x8B;
const TAG_RPC_EXPORT_CHAIN: u8 = 0x8C;
const TAG_RPC_EXPORT_CHAIN_RESP: u8 = 0x8D;
const TAG_RPC_IMPORT_CHAIN: u8 = 0x8E;
const TAG_RPC_IMPORT_CHAIN_RESP: u8 = 0x8F;
const TAG_RPC_SHUTDOWN: u8 = 0x90;
const TAG_RPC_SHUTDOWN_RESP: u8 = 0x91;
const TAG_RPC_ERROR: u8 = 0xFF;

const BOOL_FALSE: u8 = 0x00;
const BOOL_TRUE: u8 = 0x01;
const NET_MAINNET: u8 = 0x01;
const NET_DEVNET: u8 = 0x02;

/// ノードステータス応答ペイロードです。
#[derive(Clone, Debug)]
pub struct NodeStatusInfo {
    pub network: NetworkProfile,
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub tip_hash: BlockHash,
    pub state_root: MerkleRoot,
    pub difficulty: DifficultyBits,
    pub cumulative_work: CumulativeWork,
    pub mempool_len: u32,
    pub peer_count: u32,
    pub account_query: Option<(Address, Amount, AccountNonce)>,
}

/// ブロック要約（`chain` コマンド表示用）です。
#[derive(Clone, Debug)]
pub struct BlockSummary {
    pub height: BlockHeight,
    pub hash: BlockHash,
    pub prev_hash: BlockHash,
    pub tx_count: u32,
    pub difficulty: DifficultyBits,
    pub timestamp_ms: TimestampMs,
    pub state_root: MerkleRoot,
}

/// P2P およびローカル管理 RPC メッセージです。
#[derive(Clone, Debug)]
pub enum WireMessage {
    Hello {
        chain_id: ChainId,
        listen_addr: Option<SocketAddr>,
        tip_height: BlockHeight,
        tip_hash: BlockHash,
        cumulative_work: CumulativeWork,
    },
    HelloAck {
        chain_id: ChainId,
        accepted: bool,
        tip_height: BlockHeight,
        tip_hash: BlockHash,
        cumulative_work: CumulativeWork,
    },
    GetBlocks {
        start_height: BlockHeight,
        max_count: u32,
    },
    Blocks {
        blocks: Vec<Block>,
    },
    PushTx {
        wtx: WitnessedTx,
    },
    PushBlock {
        sender_listen: Option<SocketAddr>,
        block: Box<Block>,
    },
    P2pAck {
        accepted: bool,
        detail: String,
    },
    RpcGetStatus {
        address: Option<Address>,
    },
    RpcStatusResp(NodeStatusInfo),
    RpcGetAccountNonce {
        address: Address,
    },
    RpcAccountNonceResp {
        chain_id: ChainId,
        nonce: AccountNonce,
    },
    RpcSubmitTx {
        wtx: WitnessedTx,
    },
    RpcSubmitTxResp {
        txid: TxId,
        wtxid: WitnessId,
    },
    RpcMine {
        miner: Address,
        blocks: u32,
    },
    RpcMineResp {
        mined: u32,
        height: BlockHeight,
        tip_hash: BlockHash,
        state_root: MerkleRoot,
        miner_balance: Amount,
    },
    RpcGetChain,
    RpcChainResp {
        summaries: Vec<BlockSummary>,
    },
    RpcAddPeer {
        peer_addr: SocketAddr,
    },
    RpcAddPeerResp {
        peer_addr: SocketAddr,
        height: BlockHeight,
        tip_hash: BlockHash,
    },
    RpcExportChain,
    RpcExportChainResp {
        chain_id: ChainId,
        blocks: Vec<Block>,
    },
    RpcImportChain {
        blocks: Vec<Block>,
    },
    RpcImportChainResp {
        height: BlockHeight,
        tip_hash: BlockHash,
        state_root: MerkleRoot,
    },
    RpcShutdown,
    RpcShutdownResp,
    RpcError {
        message: String,
    },
}

impl WireMessage {
    /// メッセージ種別に対応する TCP ソケットタイムアウト区分を返します。
    pub const fn timeout_profile(&self) -> SocketTimeoutProfile {
        match self {
            Self::Hello { .. }
            | Self::HelloAck { .. }
            | Self::GetBlocks { .. }
            | Self::Blocks { .. }
            | Self::PushTx { .. }
            | Self::PushBlock { .. }
            | Self::P2pAck { .. } => SocketTimeoutProfile::P2p,
            Self::RpcMine { .. }
            | Self::RpcMineResp { .. }
            | Self::RpcGetChain
            | Self::RpcChainResp { .. }
            | Self::RpcAddPeer { .. }
            | Self::RpcAddPeerResp { .. }
            | Self::RpcExportChain
            | Self::RpcExportChainResp { .. }
            | Self::RpcImportChain { .. }
            | Self::RpcImportChainResp { .. } => SocketTimeoutProfile::LongRpc,
            Self::RpcGetStatus { .. }
            | Self::RpcStatusResp(_)
            | Self::RpcGetAccountNonce { .. }
            | Self::RpcAccountNonceResp { .. }
            | Self::RpcSubmitTx { .. }
            | Self::RpcSubmitTxResp { .. }
            | Self::RpcShutdown
            | Self::RpcShutdownResp
            | Self::RpcError { .. } => SocketTimeoutProfile::ShortRpc,
        }
    }

    pub fn encode_frame(&self) -> CoinResult<Vec<u8>> {
        let mut payload = BinaryWriter::new();
        let tag = self.encode_payload(&mut payload)?;
        let payload_bytes = payload.into_vec();
        if payload_bytes.len() > WireQuota::MAX_FRAME_BYTES {
            return Err(CoinError::QuotaExceeded(
                "TCP フレームペイロードが上限 (8 MiB) を超えています",
            ));
        }
        let len_u32 = u32::try_from(payload_bytes.len())
            .map_err(|_| CoinError::QuotaExceeded("フレーム長が u32 上限を超えています"))?;
        let mut frame = BinaryWriter::with_capacity(
            WireQuota::FRAME_HEADER_BYTES.saturating_add(payload_bytes.len()),
        );
        frame.write_raw(&StorageMagic::WIRE_FRAME);
        frame.write_u16(ProtocolVersion::CURRENT);
        frame.write_u8(tag);
        frame.write_u32(len_u32);
        frame.write_raw(&payload_bytes);
        Ok(frame.into_vec())
    }

    pub fn decode_frame(tag: u8, payload: &[u8]) -> CoinResult<Self> {
        let mut r = BinaryReader::new(payload);
        let msg = match tag {
            TAG_HELLO => Self::Hello {
                chain_id: ChainId::from_raw(r.read_u32()?),
                listen_addr: r.read_opt_socket_addr()?,
                tip_height: BlockHeight::from_raw(r.read_u64()?),
                tip_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                cumulative_work: CumulativeWork::from_raw(r.read_u128()?),
            },
            TAG_HELLO_ACK => Self::HelloAck {
                chain_id: ChainId::from_raw(r.read_u32()?),
                accepted: read_bool(&mut r)?,
                tip_height: BlockHeight::from_raw(r.read_u64()?),
                tip_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                cumulative_work: CumulativeWork::from_raw(r.read_u128()?),
            },
            TAG_GET_BLOCKS => Self::GetBlocks {
                start_height: BlockHeight::from_raw(r.read_u64()?),
                max_count: r.read_u32()?,
            },
            TAG_BLOCKS => {
                let count = r.read_count(WireQuota::MAX_BLOCKS_PER_BATCH as usize)?;
                let mut blocks = Vec::with_capacity(count);
                for _ in 0..count {
                    blocks.push(Block::decode(&mut r)?);
                }
                Self::Blocks { blocks }
            }
            TAG_PUSH_TX => Self::PushTx {
                wtx: WitnessedTx::decode(&mut r)?,
            },
            TAG_PUSH_BLOCK => Self::PushBlock {
                sender_listen: r.read_opt_socket_addr()?,
                block: Box::new(Block::decode(&mut r)?),
            },
            TAG_P2P_ACK => Self::P2pAck {
                accepted: read_bool(&mut r)?,
                detail: r.read_str(WireQuota::MAX_STRING_BYTES)?,
            },
            TAG_RPC_GET_STATUS => Self::RpcGetStatus {
                address: read_opt_address(&mut r)?,
            },
            TAG_RPC_STATUS_RESP => {
                let network = match r.read_u8()? {
                    NET_MAINNET => NetworkProfile::Mainnet,
                    NET_DEVNET => NetworkProfile::Devnet,
                    other => {
                        return Err(CoinError::InvalidEncoding(format!(
                            "未知のネットワークタグ: 0x{other:02x}"
                        )));
                    }
                };
                let chain_id = ChainId::from_raw(r.read_u32()?);
                let height = BlockHeight::from_raw(r.read_u64()?);
                let tip_hash = BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?);
                let state_root = MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?);
                let difficulty = DifficultyBits::create_consensus(r.read_u8()?)?;
                let cumulative_work = CumulativeWork::from_raw(r.read_u128()?);
                let mempool_len = r.read_u32()?;
                let peer_count = r.read_u32()?;
                let account_query = match r.read_u8()? {
                    BOOL_FALSE => None,
                    BOOL_TRUE => {
                        let addr = Address::from_raw_bytes(&r.read_fixed::<ADDRESS_RAW_LEN>()?)?;
                        let balance = Amount::from_raw(r.read_u64()?);
                        let nonce = AccountNonce::from_raw(r.read_u64()?);
                        Some((addr, balance, nonce))
                    }
                    other => {
                        return Err(CoinError::InvalidEncoding(format!(
                            "不正な口座応答タグ: 0x{other:02x}"
                        )));
                    }
                };
                Self::RpcStatusResp(NodeStatusInfo {
                    network,
                    chain_id,
                    height,
                    tip_hash,
                    state_root,
                    difficulty,
                    cumulative_work,
                    mempool_len,
                    peer_count,
                    account_query,
                })
            }
            TAG_RPC_GET_ACCOUNT_NONCE => Self::RpcGetAccountNonce {
                address: Address::from_raw_bytes(&r.read_fixed::<ADDRESS_RAW_LEN>()?)?,
            },
            TAG_RPC_ACCOUNT_NONCE_RESP => Self::RpcAccountNonceResp {
                chain_id: ChainId::from_raw(r.read_u32()?),
                nonce: AccountNonce::from_raw(r.read_u64()?),
            },
            TAG_RPC_SUBMIT_TX => Self::RpcSubmitTx {
                wtx: WitnessedTx::decode(&mut r)?,
            },
            TAG_RPC_SUBMIT_TX_RESP => Self::RpcSubmitTxResp {
                txid: TxId::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                wtxid: WitnessId::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            },
            TAG_RPC_MINE => Self::RpcMine {
                miner: Address::from_raw_bytes(&r.read_fixed::<ADDRESS_RAW_LEN>()?)?,
                blocks: r.read_u32()?,
            },
            TAG_RPC_MINE_RESP => Self::RpcMineResp {
                mined: r.read_u32()?,
                height: BlockHeight::from_raw(r.read_u64()?),
                tip_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                state_root: MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                miner_balance: Amount::from_raw(r.read_u64()?),
            },
            TAG_RPC_GET_CHAIN => Self::RpcGetChain,
            TAG_RPC_CHAIN_RESP => {
                let count = r.read_count(WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
                let mut summaries = Vec::with_capacity(count);
                for _ in 0..count {
                    summaries.push(BlockSummary {
                        height: BlockHeight::from_raw(r.read_u64()?),
                        hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                        prev_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                        tx_count: r.read_u32()?,
                        difficulty: DifficultyBits::create_consensus(r.read_u8()?)?,
                        timestamp_ms: TimestampMs::from_raw(r.read_u64()?),
                        state_root: MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                    });
                }
                Self::RpcChainResp { summaries }
            }
            TAG_RPC_ADD_PEER => Self::RpcAddPeer {
                peer_addr: r.read_socket_addr()?,
            },
            TAG_RPC_ADD_PEER_RESP => Self::RpcAddPeerResp {
                peer_addr: r.read_socket_addr()?,
                height: BlockHeight::from_raw(r.read_u64()?),
                tip_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            },
            TAG_RPC_EXPORT_CHAIN => Self::RpcExportChain,
            TAG_RPC_EXPORT_CHAIN_RESP => {
                let chain_id = ChainId::from_raw(r.read_u32()?);
                let count = r.read_count(WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
                let mut blocks = Vec::with_capacity(count);
                for _ in 0..count {
                    blocks.push(Block::decode(&mut r)?);
                }
                Self::RpcExportChainResp { chain_id, blocks }
            }
            TAG_RPC_IMPORT_CHAIN => {
                let count = r.read_count(WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
                let mut blocks = Vec::with_capacity(count);
                for _ in 0..count {
                    blocks.push(Block::decode(&mut r)?);
                }
                Self::RpcImportChain { blocks }
            }
            TAG_RPC_IMPORT_CHAIN_RESP => Self::RpcImportChainResp {
                height: BlockHeight::from_raw(r.read_u64()?),
                tip_hash: BlockHash::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
                state_root: MerkleRoot::from_bytes(r.read_fixed::<HASH_BYTES_LEN>()?),
            },
            TAG_RPC_SHUTDOWN => Self::RpcShutdown,
            TAG_RPC_SHUTDOWN_RESP => Self::RpcShutdownResp,
            TAG_RPC_ERROR => Self::RpcError {
                message: r.read_str(WireQuota::MAX_STRING_BYTES)?,
            },
            _ => {
                return Err(CoinError::InvalidEncoding(format!(
                    "未知のメッセージタグです: 0x{tag:02x}"
                )));
            }
        };
        r.ensure_finished()?;
        Ok(msg)
    }

    fn encode_payload(&self, w: &mut BinaryWriter) -> CoinResult<u8> {
        let tag = match self {
            Self::Hello {
                chain_id,
                listen_addr,
                tip_height,
                tip_hash,
                cumulative_work,
            } => {
                w.write_u32(chain_id.as_u32());
                w.write_opt_socket_addr(listen_addr.as_ref());
                w.write_u64(tip_height.as_u64());
                w.write_raw(tip_hash.as_bytes());
                w.write_u128(cumulative_work.as_u128());
                TAG_HELLO
            }
            Self::HelloAck {
                chain_id,
                accepted,
                tip_height,
                tip_hash,
                cumulative_work,
            } => {
                w.write_u32(chain_id.as_u32());
                write_bool(w, *accepted);
                w.write_u64(tip_height.as_u64());
                w.write_raw(tip_hash.as_bytes());
                w.write_u128(cumulative_work.as_u128());
                TAG_HELLO_ACK
            }
            Self::GetBlocks {
                start_height,
                max_count,
            } => {
                w.write_u64(start_height.as_u64());
                w.write_u32(*max_count);
                TAG_GET_BLOCKS
            }
            Self::Blocks { blocks } => {
                w.write_count(blocks.len(), WireQuota::MAX_BLOCKS_PER_BATCH as usize)?;
                for blk in blocks {
                    blk.encode(w)?;
                }
                TAG_BLOCKS
            }
            Self::PushTx { wtx } => {
                wtx.encode(w)?;
                TAG_PUSH_TX
            }
            Self::PushBlock {
                sender_listen,
                block,
            } => {
                w.write_opt_socket_addr(sender_listen.as_ref());
                block.encode(w)?;
                TAG_PUSH_BLOCK
            }
            Self::P2pAck { accepted, detail } => {
                write_bool(w, *accepted);
                w.write_str(detail, WireQuota::MAX_STRING_BYTES)?;
                TAG_P2P_ACK
            }
            Self::RpcGetStatus { address } => {
                write_opt_address(w, address.as_ref());
                TAG_RPC_GET_STATUS
            }
            Self::RpcStatusResp(info) => {
                let net_tag = match info.network {
                    NetworkProfile::Mainnet => NET_MAINNET,
                    NetworkProfile::Devnet => NET_DEVNET,
                };
                w.write_u8(net_tag);
                w.write_u32(info.chain_id.as_u32());
                w.write_u64(info.height.as_u64());
                w.write_raw(info.tip_hash.as_bytes());
                w.write_raw(info.state_root.as_bytes());
                w.write_u8(info.difficulty.as_u8());
                w.write_u128(info.cumulative_work.as_u128());
                w.write_u32(info.mempool_len);
                w.write_u32(info.peer_count);
                match info.account_query {
                    None => w.write_u8(BOOL_FALSE),
                    Some((addr, bal, nonce)) => {
                        w.write_u8(BOOL_TRUE);
                        w.write_raw(&addr.to_raw_bytes());
                        w.write_u64(bal.as_u64());
                        w.write_u64(nonce.as_u64());
                    }
                }
                TAG_RPC_STATUS_RESP
            }
            Self::RpcGetAccountNonce { address } => {
                w.write_raw(&address.to_raw_bytes());
                TAG_RPC_GET_ACCOUNT_NONCE
            }
            Self::RpcAccountNonceResp { chain_id, nonce } => {
                w.write_u32(chain_id.as_u32());
                w.write_u64(nonce.as_u64());
                TAG_RPC_ACCOUNT_NONCE_RESP
            }
            Self::RpcSubmitTx { wtx } => {
                wtx.encode(w)?;
                TAG_RPC_SUBMIT_TX
            }
            Self::RpcSubmitTxResp { txid, wtxid } => {
                w.write_raw(txid.as_bytes());
                w.write_raw(wtxid.as_bytes());
                TAG_RPC_SUBMIT_TX_RESP
            }
            Self::RpcMine { miner, blocks } => {
                w.write_raw(&miner.to_raw_bytes());
                w.write_u32(*blocks);
                TAG_RPC_MINE
            }
            Self::RpcMineResp {
                mined,
                height,
                tip_hash,
                state_root,
                miner_balance,
            } => {
                w.write_u32(*mined);
                w.write_u64(height.as_u64());
                w.write_raw(tip_hash.as_bytes());
                w.write_raw(state_root.as_bytes());
                w.write_u64(miner_balance.as_u64());
                TAG_RPC_MINE_RESP
            }
            Self::RpcGetChain => TAG_RPC_GET_CHAIN,
            Self::RpcChainResp { summaries } => {
                w.write_count(summaries.len(), WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
                for s in summaries {
                    w.write_u64(s.height.as_u64());
                    w.write_raw(s.hash.as_bytes());
                    w.write_raw(s.prev_hash.as_bytes());
                    w.write_u32(s.tx_count);
                    w.write_u8(s.difficulty.as_u8());
                    w.write_u64(s.timestamp_ms.as_u64());
                    w.write_raw(s.state_root.as_bytes());
                }
                TAG_RPC_CHAIN_RESP
            }
            Self::RpcAddPeer { peer_addr } => {
                w.write_socket_addr(peer_addr);
                TAG_RPC_ADD_PEER
            }
            Self::RpcAddPeerResp {
                peer_addr,
                height,
                tip_hash,
            } => {
                w.write_socket_addr(peer_addr);
                w.write_u64(height.as_u64());
                w.write_raw(tip_hash.as_bytes());
                TAG_RPC_ADD_PEER_RESP
            }
            Self::RpcExportChain => TAG_RPC_EXPORT_CHAIN,
            Self::RpcExportChainResp { chain_id, blocks } => {
                w.write_u32(chain_id.as_u32());
                w.write_count(blocks.len(), WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
                for blk in blocks {
                    blk.encode(w)?;
                }
                TAG_RPC_EXPORT_CHAIN_RESP
            }
            Self::RpcImportChain { blocks } => {
                w.write_count(blocks.len(), WireQuota::MAX_CHAIN_EXPORT_BLOCKS)?;
                for blk in blocks {
                    blk.encode(w)?;
                }
                TAG_RPC_IMPORT_CHAIN
            }
            Self::RpcImportChainResp {
                height,
                tip_hash,
                state_root,
            } => {
                w.write_u64(height.as_u64());
                w.write_raw(tip_hash.as_bytes());
                w.write_raw(state_root.as_bytes());
                TAG_RPC_IMPORT_CHAIN_RESP
            }
            Self::RpcShutdown => TAG_RPC_SHUTDOWN,
            Self::RpcShutdownResp => TAG_RPC_SHUTDOWN_RESP,
            Self::RpcError { message } => {
                w.write_str(message, WireQuota::MAX_STRING_BYTES)?;
                TAG_RPC_ERROR
            }
        };
        Ok(tag)
    }
}

fn write_bool(w: &mut BinaryWriter, value: bool) {
    w.write_u8(if value { BOOL_TRUE } else { BOOL_FALSE });
}

fn read_bool(r: &mut BinaryReader<'_>) -> CoinResult<bool> {
    match r.read_u8()? {
        BOOL_FALSE => Ok(false),
        BOOL_TRUE => Ok(true),
        other => Err(CoinError::InvalidEncoding(format!(
            "不正な bool タグ: 0x{other:02x}"
        ))),
    }
}

fn write_opt_address(w: &mut BinaryWriter, addr: Option<&Address>) {
    match addr {
        None => w.write_u8(BOOL_FALSE),
        Some(a) => {
            w.write_u8(BOOL_TRUE);
            w.write_raw(&a.to_raw_bytes());
        }
    }
}

fn read_opt_address(r: &mut BinaryReader<'_>) -> CoinResult<Option<Address>> {
    match r.read_u8()? {
        BOOL_FALSE => Ok(None),
        BOOL_TRUE => Ok(Some(Address::from_raw_bytes(
            &r.read_fixed::<ADDRESS_RAW_LEN>()?,
        )?)),
        other => Err(CoinError::InvalidEncoding(format!(
            "不正な Option<Address> タグ: 0x{other:02x}"
        ))),
    }
}

/// フレームヘッダのメッセージタグからタイムアウト区分を判定します。
pub fn timeout_profile_for_tag(tag: u8) -> CoinResult<SocketTimeoutProfile> {
    match tag {
        TAG_HELLO..=TAG_P2P_ACK => Ok(SocketTimeoutProfile::P2p),
        TAG_RPC_MINE
        | TAG_RPC_MINE_RESP
        | TAG_RPC_GET_CHAIN
        | TAG_RPC_CHAIN_RESP
        | TAG_RPC_ADD_PEER
        | TAG_RPC_ADD_PEER_RESP
        | TAG_RPC_EXPORT_CHAIN
        | TAG_RPC_EXPORT_CHAIN_RESP
        | TAG_RPC_IMPORT_CHAIN
        | TAG_RPC_IMPORT_CHAIN_RESP => Ok(SocketTimeoutProfile::LongRpc),
        TAG_RPC_GET_STATUS
        | TAG_RPC_STATUS_RESP
        | TAG_RPC_GET_ACCOUNT_NONCE
        | TAG_RPC_ACCOUNT_NONCE_RESP
        | TAG_RPC_SUBMIT_TX
        | TAG_RPC_SUBMIT_TX_RESP
        | TAG_RPC_SHUTDOWN
        | TAG_RPC_SHUTDOWN_RESP
        | TAG_RPC_ERROR => Ok(SocketTimeoutProfile::ShortRpc),
        _ => Err(CoinError::InvalidEncoding(format!(
            "未知のメッセージタグです: 0x{tag:02x}"
        ))),
    }
}

/// 用途別タイムアウト区分を TCP ストリームへ適用します。
pub fn configure_stream_profile(
    stream: &TcpStream,
    profile: SocketTimeoutProfile,
) -> CoinResult<()> {
    let _ = stream.set_nodelay(true);
    stream
        .set_read_timeout(profile.read_timeout())
        .map_err(|e| CoinError::NetworkError(format!("読み取りタイムアウト設定失敗: {e}")))?;
    stream
        .set_write_timeout(profile.write_timeout())
        .map_err(|e| CoinError::NetworkError(format!("書き込みタイムアウト設定失敗: {e}")))
}

pub async fn send_message_async(stream: &mut TcpStream, msg: &WireMessage) -> CoinResult<()> {
    let frame = msg.encode_frame()?;
    stream
        .write_all_async(&frame)
        .await
        .map_err(|e| CoinError::NetworkError(format!("フレーム送信失敗: {e}")))?;
    stream
        .flush_async()
        .await
        .map_err(|e| CoinError::NetworkError(format!("フレームフラッシュ失敗: {e}")))
}

async fn recv_frame_with_policy_async(
    stream: &mut TcpStream,
    adapt_server_timeout: bool,
) -> CoinResult<WireMessage> {
    let mut header = [0u8; WireQuota::FRAME_HEADER_BYTES];
    stream
        .read_exact_async(&mut header)
        .await
        .map_err(|e| CoinError::NetworkError(format!("フレームヘッダ受信失敗: {e}")))?;
    let mut h_reader = BinaryReader::new(&header);
    let magic = h_reader.read_fixed::<{ StorageMagic::MAGIC_BYTES }>()?;
    if magic != StorageMagic::WIRE_FRAME {
        return Err(CoinError::InvalidEncoding(String::from(
            "TCP フレームマジックが DCMG ではありません",
        )));
    }
    let version = h_reader.read_u16()?;
    if version != ProtocolVersion::CURRENT {
        return Err(CoinError::InvalidEncoding(format!(
            "未対応のフレームバージョンです: {version}"
        )));
    }
    let tag = h_reader.read_u8()?;
    let tag_profile = timeout_profile_for_tag(tag)?;
    let payload_len = usize::try_from(h_reader.read_u32()?)
        .map_err(|_| CoinError::QuotaExceeded("フレーム長が usize 上限を超えています"))?;
    if payload_len > WireQuota::MAX_FRAME_BYTES {
        return Err(CoinError::QuotaExceeded(
            "受信フレーム長が上限 (8 MiB) を超えています",
        ));
    }
    if adapt_server_timeout && tag_profile != SocketTimeoutProfile::P2p {
        configure_stream_profile(stream, tag_profile)?;
    }
    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        stream
            .read_exact_async(&mut payload)
            .await
            .map_err(|e| CoinError::NetworkError(format!("フレーム本体受信失敗: {e}")))?;
    }
    WireMessage::decode_frame(tag, &payload)
}

/// クライアント側で応答フレームを受信します（送信前に設定した要求プロファイルを維持）。
pub async fn recv_message_async(stream: &mut TcpStream) -> CoinResult<WireMessage> {
    recv_frame_with_policy_async(stream, false).await
}

/// サーバー側で要求フレームを受信し、ヘッダ種別に応じてタイムアウト区分を昇格させます。
pub async fn recv_server_request_async(stream: &mut TcpStream) -> CoinResult<WireMessage> {
    recv_frame_with_policy_async(stream, true).await
}

pub async fn exchange_async(addr: SocketAddr, req: &WireMessage) -> CoinResult<WireMessage> {
    let profile = req.timeout_profile();
    let mut stream = TcpStream::connect_timeout_async(addr, profile.connect_timeout())
        .await
        .map_err(|e| CoinError::NetworkError(format!("接続失敗 ({addr}): {e}")))?;
    configure_stream_profile(&stream, profile)?;
    send_message_async(&mut stream, req).await?;
    recv_message_async(&mut stream).await
}
