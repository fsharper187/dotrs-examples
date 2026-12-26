use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::domain::{
    DotPath, FormatDefaults, PathSegment, SampleQuota, TextSampleError, ValueEolPolicy,
    ValueTypeHint,
};

/// 全 6 構造化フォーマット間で共通利用する挿入順序保持の中間木
#[derive(Clone, Debug)]
pub enum DataNode {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    DateTime(String),
    String(String),
    Array(Vec<DataNode>),
    Map(Vec<(String, DataNode)>),
}

impl DataNode {
    /// 空マップを生成します。
    pub const fn empty_map() -> Self {
        Self::Map(Vec::new())
    }

    /// 診断出力用のルート種別文字列を返します。
    pub const fn root_kind_str(&self) -> &'static str {
        match self {
            Self::Array(_) => "array",
            _ => "map",
        }
    }

    /// ルート直下の要素数を返します。
    pub fn top_entries(&self) -> usize {
        match self {
            Self::Map(entries) => entries.len(),
            Self::Array(items) => items.len(),
            Self::Null => 0,
            _ => 1,
        }
    }

    /// ネスト深度が安全上限以内であることを検証します。
    pub fn validate_depth(&self, max_depth: usize) -> Result<(), TextSampleError> {
        let mut stack: Vec<(&DataNode, usize)> = Vec::new();
        stack.push((self, 0));
        while let Some((node, depth)) = stack.pop() {
            if depth > max_depth {
                return Err(TextSampleError::QuotaExceeded(format!(
                    "データのネスト深さが上限 ({max_depth}) を超えました"
                )));
            }
            match node {
                Self::Array(items) => {
                    for item in items {
                        stack.push((item, depth.saturating_add(1)));
                    }
                }
                Self::Map(entries) => {
                    for (_, val) in entries {
                        stack.push((val, depth.saturating_add(1)));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// すべての文字列スカラー value の中身に対して値改行ポリシーを再帰適用します。
    pub fn apply_value_eol_policy(&mut self, policy: ValueEolPolicy) {
        if matches!(policy, ValueEolPolicy::Preserve) {
            return;
        }
        let mut stack: Vec<&mut DataNode> = Vec::new();
        stack.push(self);
        while let Some(node) = stack.pop() {
            match node {
                Self::String(text) => {
                    let converted = policy.apply_to_string(text);
                    *text = converted;
                }
                Self::Array(items) => {
                    for item in items {
                        stack.push(item);
                    }
                }
                Self::Map(entries) => {
                    for (_, val) in entries {
                        stack.push(val);
                    }
                }
                _ => {}
            }
        }
    }

    /// マップへキーと値を挿入または既存位置で上書きします。
    pub fn map_insert(&mut self, key: String, value: DataNode) {
        let Self::Map(entries) = self else {
            return;
        };
        if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == &key) {
            *slot = value;
        } else {
            entries.push((key, value));
        }
    }

    /// ドットパスで子孫ノードを参照します。
    pub fn get_by_path(&self, path: &DotPath) -> Option<&DataNode> {
        let mut current = self;
        for seg in path.segments() {
            match (current, seg) {
                (Self::Map(entries), PathSegment::Key(key)) => {
                    current = entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)?;
                }
                (Self::Map(entries), PathSegment::Index(idx)) => {
                    let key_str = format!("{idx}");
                    current = entries
                        .iter()
                        .find(|(k, _)| k == &key_str)
                        .map(|(_, v)| v)?;
                }
                (Self::Array(items), PathSegment::Index(idx)) => {
                    current = items.get(*idx)?;
                }
                (Self::Array(items), PathSegment::Key(key)) => {
                    let idx = key.parse::<usize>().ok()?;
                    current = items.get(idx)?;
                }
                _ => return None,
            }
        }
        Some(current)
    }

    /// ドットパスへ値を設定します（未存在の中間キーは空マップとして補完）。
    pub fn set_by_path(&mut self, path: &DotPath, value: DataNode) -> Result<(), TextSampleError> {
        let Some((last, parents)) = path.segments().split_last() else {
            return Err(TextSampleError::InvalidArgument(String::from(
                "ドットパスが空です",
            )));
        };
        let mut current = self;
        for seg in parents {
            match seg {
                PathSegment::Key(key) => {
                    if !matches!(current, Self::Map(_)) {
                        return Err(TextSampleError::TypeConversionError(format!(
                            "パス '{key}' の親がオブジェクトではありません"
                        )));
                    }
                    if let Self::Map(entries) = current {
                        if let Some(pos) = entries.iter().position(|(k, _)| k == key) {
                            current = entries
                                .get_mut(pos)
                                .map(|(_, v)| v)
                                .ok_or_else(|| TextSampleError::KeyNotFound(key.clone()))?;
                        } else {
                            entries.push((key.clone(), Self::empty_map()));
                            current = entries
                                .last_mut()
                                .map(|(_, v)| v)
                                .ok_or_else(|| TextSampleError::KeyNotFound(key.clone()))?;
                        }
                    }
                }
                PathSegment::Index(idx) => {
                    if let Self::Array(items) = current {
                        current = items.get_mut(*idx).ok_or_else(|| {
                            TextSampleError::KeyNotFound(format!(
                                "配列インデックス {idx} が範囲外です"
                            ))
                        })?;
                    } else if let Self::Map(entries) = current {
                        let key_str = format!("{idx}");
                        if let Some(pos) = entries.iter().position(|(k, _)| k == &key_str) {
                            current = entries
                                .get_mut(pos)
                                .map(|(_, v)| v)
                                .ok_or_else(|| TextSampleError::KeyNotFound(key_str))?;
                        } else {
                            entries.push((key_str.clone(), Self::empty_map()));
                            current = entries
                                .last_mut()
                                .map(|(_, v)| v)
                                .ok_or_else(|| TextSampleError::KeyNotFound(key_str))?;
                        }
                    } else {
                        return Err(TextSampleError::TypeConversionError(format!(
                            "配列インデックス '{idx}' の親が配列またはマップではありません"
                        )));
                    }
                }
            }
        }
        match (current, last) {
            (node @ Self::Map(_), seg) => {
                node.map_insert(seg.as_key_string(), value);
                Ok(())
            }
            (Self::Array(items), PathSegment::Index(idx)) => {
                if let Some(slot) = items.get_mut(*idx) {
                    *slot = value;
                    Ok(())
                } else if *idx == items.len() && *idx <= SampleQuota::MAX_ARRAY_INDEX {
                    items.push(value);
                    Ok(())
                } else {
                    Err(TextSampleError::KeyNotFound(format!(
                        "配列インデックス {idx} が範囲外です"
                    )))
                }
            }
            _ => Err(TextSampleError::TypeConversionError(String::from(
                "設定先パスとデータ構造の型が一致しません",
            ))),
        }
    }

    /// スカラーノードを引用符なしの生文字列へ変換します（`get --out-format raw` や CSV / KV 用）。
    pub fn to_raw_scalar_string(&self) -> Option<String> {
        match self {
            Self::Null => Some(String::from("null")),
            Self::Bool(b) => Some(String::from(if *b { "true" } else { "false" })),
            Self::Int(n) => Some(format!("{n}")),
            Self::Float(f) => Some(format_canonical_float(*f)),
            Self::DateTime(dt) => Some(dt.clone()),
            Self::String(s) => Some(s.clone()),
            Self::Array(_) | Self::Map(_) => None,
        }
    }
}

/// 浮動小数点を正規文字列へ変換します（整数値の float にも `.0` を補って型を保つ）。
pub fn format_canonical_float(value: f64) -> String {
    if value.is_nan() {
        return String::from("NaN");
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            String::from("-inf")
        } else {
            String::from("inf")
        };
    }
    let formatted = format!("{value}");
    if formatted.contains(['.', 'e', 'E']) {
        formatted
    } else {
        format!("{formatted}.0")
    }
}

/// `set --value` 用の型ヒント付き値解析
pub fn parse_typed_value(raw: &str, hint: ValueTypeHint) -> Result<DataNode, TextSampleError> {
    match hint {
        ValueTypeHint::String => Ok(DataNode::String(String::from(raw))),
        ValueTypeHint::Null => {
            if raw.is_empty() || raw.eq_ignore_ascii_case("null") {
                Ok(DataNode::Null)
            } else {
                Err(TextSampleError::TypeConversionError(format!(
                    "null 型として解釈できない値です: {raw}"
                )))
            }
        }
        ValueTypeHint::Bool => match raw {
            "true" | "TRUE" | "True" => Ok(DataNode::Bool(true)),
            "false" | "FALSE" | "False" => Ok(DataNode::Bool(false)),
            _ => Err(TextSampleError::TypeConversionError(format!(
                "bool 型として解釈できない値です: {raw}"
            ))),
        },
        ValueTypeHint::Int => raw.parse::<i64>().map(DataNode::Int).map_err(|_| {
            TextSampleError::TypeConversionError(format!("整数として解釈できません: {raw}"))
        }),
        ValueTypeHint::Float => {
            let parsed = raw.parse::<f64>().map_err(|_| {
                TextSampleError::TypeConversionError(format!(
                    "浮動小数点として解釈できません: {raw}"
                ))
            })?;
            if !parsed.is_finite() {
                return Err(TextSampleError::TypeConversionError(format!(
                    "有限の浮動小数点ではありません: {raw}"
                )));
            }
            Ok(DataNode::Float(parsed))
        }
        ValueTypeHint::Auto => Ok(match raw {
            "true" => DataNode::Bool(true),
            "false" => DataNode::Bool(false),
            "null" => DataNode::Null,
            _ => {
                if let Ok(n) = raw.parse::<i64>() {
                    DataNode::Int(n)
                } else if let Ok(f) = raw.parse::<f64>()
                    && f.is_finite()
                {
                    DataNode::Float(f)
                } else {
                    DataNode::String(String::from(raw))
                }
            }
        }),
    }
}

/// XML / CSV / KeyValue のテキスト値から型を安全に復元します（`"080"` や `"1.10"` は文字列保護）。
pub fn infer_canonical_scalar(text: &str) -> DataNode {
    if text == "true" {
        return DataNode::Bool(true);
    }
    if text == "false" {
        return DataNode::Bool(false);
    }
    if is_canonical_int_literal(text)
        && let Ok(n) = text.parse::<i64>()
    {
        return DataNode::Int(n);
    }
    if is_canonical_float_literal(text)
        && let Ok(f) = text.parse::<f64>()
        && f.is_finite()
        && format_canonical_float(f) == text
    {
        return DataNode::Float(f);
    }
    DataNode::String(String::from(text))
}

fn is_canonical_int_literal(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits == "0" {
        return !text.starts_with('-');
    }
    let mut chars = digits.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    matches!(first, '1'..='9') && chars.all(|c| c.is_ascii_digit())
}

fn is_canonical_float_literal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let Some((int_part, frac_part)) = body.split_once('.') else {
        return false;
    };
    if frac_part.is_empty() || !frac_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    int_part == "0" || {
        let mut chars = int_part.chars();
        matches!(chars.next(), Some('1'..='9')) && chars.all(|c| c.is_ascii_digit())
    }
}

/// `DataNode` をドット区切りキー・値ペアへフラット展開します（CSV・KeyValue 出力用）。
pub fn flatten_node_to_pairs(node: &DataNode, prefix: &str, out: &mut Vec<(String, String)>) {
    match node {
        DataNode::Map(entries) => {
            for (k, v) in entries {
                let next_key = join_flat_key(prefix, k);
                flatten_node_to_pairs(v, &next_key, out);
            }
        }
        DataNode::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                let idx_str = format!("{idx}");
                let next_key = join_flat_key(prefix, &idx_str);
                flatten_node_to_pairs(item, &next_key, out);
            }
        }
        DataNode::Null => {
            out.push((String::from(prefix), String::new()));
        }
        other => {
            if let Some(raw) = other.to_raw_scalar_string() {
                out.push((String::from(prefix), raw));
            }
        }
    }
}

fn join_flat_key(prefix: &str, segment: &str) -> String {
    let escaped = escape_flat_segment(segment);
    if prefix.is_empty() {
        escaped
    } else {
        format!("{prefix}.{escaped}")
    }
}

fn escape_flat_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for ch in seg.chars() {
        if matches!(ch, '.' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// フラットな `(key, value)` ペア列をネストした `DataNode` へ復元します。
pub fn unflatten_pairs_to_node(pairs: &[(String, String)]) -> Result<DataNode, TextSampleError> {
    let mut root = DataNode::empty_map();
    for (raw_key, raw_val) in pairs {
        if raw_key.is_empty() {
            continue;
        }
        let path = DotPath::parse(raw_key)?;
        if path.segments().len() > SampleQuota::MAX_NESTING_DEPTH {
            return Err(TextSampleError::QuotaExceeded(format!(
                "展開後のネスト深さが上限 ({}) を超えました",
                SampleQuota::MAX_NESTING_DEPTH
            )));
        }
        let val = infer_canonical_scalar(raw_val);
        insert_unflattened(&mut root, path.segments(), val)?;
    }
    Ok(normalize_numeric_maps(root))
}

fn insert_unflattened(
    node: &mut DataNode,
    segments: &[PathSegment],
    value: DataNode,
) -> Result<(), TextSampleError> {
    let Some((first, rest)) = segments.split_first() else {
        return Ok(());
    };
    let key = first.as_key_string();
    if let PathSegment::Index(idx) = first
        && *idx > SampleQuota::MAX_ARRAY_INDEX
    {
        return Err(TextSampleError::QuotaExceeded(format!(
            "配列インデックス {idx} が安全上限 ({}) を超えました",
            SampleQuota::MAX_ARRAY_INDEX
        )));
    }
    if rest.is_empty() {
        node.map_insert(key, value);
        return Ok(());
    }
    if let DataNode::Map(entries) = node {
        let pos = if let Some(found) = entries.iter().position(|(k, _)| k == &key) {
            found
        } else {
            entries.push((key.clone(), DataNode::empty_map()));
            entries.len().saturating_sub(1)
        };
        if let Some((_, child)) = entries.get_mut(pos) {
            if !matches!(child, DataNode::Map(_)) {
                *child = DataNode::empty_map();
            }
            insert_unflattened(child, rest, value)?;
        }
    }
    Ok(())
}

/// 連番キー `"0"`, `"1"`, ... のみを持つマップを配列へ復元します。
fn normalize_numeric_maps(node: DataNode) -> DataNode {
    match node {
        DataNode::Map(entries) => {
            let children: Vec<(String, DataNode)> = entries
                .into_iter()
                .map(|(k, v)| (k, normalize_numeric_maps(v)))
                .collect();
            if is_contiguous_array_map(&children) {
                let mut pairs: Vec<(usize, DataNode)> = Vec::with_capacity(children.len());
                for (k, v) in children {
                    if let Ok(idx) = k.parse::<usize>() {
                        pairs.push((idx, v));
                    } else {
                        return DataNode::empty_map();
                    }
                }
                pairs.sort_by_key(|(idx, _)| *idx);
                DataNode::Array(pairs.into_iter().map(|(_, v)| v).collect())
            } else {
                DataNode::Map(children)
            }
        }
        DataNode::Array(items) => {
            DataNode::Array(items.into_iter().map(normalize_numeric_maps).collect())
        }
        other => other,
    }
}

fn is_contiguous_array_map(entries: &[(String, DataNode)]) -> bool {
    if entries.is_empty() {
        return false;
    }
    let mut seen = alloc::vec![false; entries.len()];
    for (k, _) in entries {
        if !is_canonical_int_literal(k) || k.starts_with('-') {
            return false;
        }
        let Ok(idx) = k.parse::<usize>() else {
            return false;
        };
        let Some(flag) = seen.get_mut(idx) else {
            return false;
        };
        if *flag {
            return false;
        }
        *flag = true;
    }
    seen.into_iter().all(|f| f)
}

/// `Map` の配列を CSV 出力用の `(headers, rows)` へフラット変換します。
pub fn table_nodes_to_csv_data(
    node: &DataNode,
) -> Result<(Vec<String>, Vec<Vec<String>>), TextSampleError> {
    let rows_src: Vec<&DataNode> = match node {
        DataNode::Array(items) => items.iter().collect(),
        DataNode::Map(_) => alloc::vec![node],
        _ => {
            return Err(TextSampleError::TypeConversionError(String::from(
                "CSV へ変換できるのはオブジェクトまたはオブジェクト配列のみです",
            )));
        }
    };
    let mut headers: Vec<String> = Vec::new();
    let mut flattened_rows: Vec<Vec<(String, String)>> = Vec::with_capacity(rows_src.len());
    for row_node in rows_src {
        let mut pairs: Vec<(String, String)> = Vec::new();
        match row_node {
            DataNode::Map(_) => flatten_node_to_pairs(row_node, "", &mut pairs),
            other => {
                let raw = other.to_raw_scalar_string().unwrap_or_default();
                pairs.push((String::from(FormatDefaults::DEFAULT_ROOT_KEY), raw));
            }
        }
        for (k, _) in &pairs {
            if !headers.iter().any(|h| h == k) {
                headers.push(k.clone());
            }
        }
        flattened_rows.push(pairs);
    }
    let mut rows: Vec<Vec<String>> = Vec::with_capacity(flattened_rows.len());
    for pairs in flattened_rows {
        let mut row: Vec<String> = Vec::with_capacity(headers.len());
        for col in &headers {
            let val = pairs
                .iter()
                .find(|(k, _)| k == col)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            row.push(val);
        }
        rows.push(row);
    }
    Ok((headers, rows))
}

/// ASCII 基数表記から整数へ変換する際に用いるユーティリティ定数利用確認（単体警告抑止なし）
#[allow(dead_code)]
pub const fn decimal_radix() -> u32 {
    FormatDefaults::DECIMAL_RADIX
}
