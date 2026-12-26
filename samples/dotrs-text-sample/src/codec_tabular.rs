use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use dotrs::System::Text::Csv::{CsvOptions, CsvReader, CsvRecord, CsvWriter};
use dotrs::System::Text::{KeyValueDocument, KeyValueFormat};
use dotrs::System::Xml::{
    DtdPolicy, XAttribute, XDocument, XElement, XName, XNode, XmlQuota, XmlReaderSettings,
    XmlWriter, XmlWriterSettings,
};

use crate::domain::{
    DataFormat, DetectedEol, DocEolPolicy, DotPath, FormatDefaults, NullPolicy, SampleQuota,
    TextSampleError, ValueEolPolicy, detect_kv_format,
};
use crate::model::{
    DataNode, flatten_node_to_pairs, infer_canonical_scalar, table_nodes_to_csv_data,
    unflatten_pairs_to_node,
};
use crate::text_io;

/// XXE 完全遮断およびクォータ適用の XML 読み込み設定を返します。
pub fn xml_reader_settings() -> XmlReaderSettings {
    let mut quota = XmlQuota::new();
    quota.max_depth = SampleQuota::MAX_NESTING_DEPTH;
    quota.max_characters_in_document = SampleQuota::MAX_INPUT_BYTES;
    XmlReaderSettings::new()
        .with_dtd_policy(DtdPolicy::Prohibit)
        .with_quota(quota)
}

/// XML テキストを `DataNode` へ変換します。
pub fn parse_xml_to_node(text: &str) -> Result<DataNode, TextSampleError> {
    let settings = xml_reader_settings();
    let doc = XDocument::parse_with_settings(text, &settings)
        .map_err(|e| TextSampleError::ParseError(format!("XML 解析エラー: {e}")))?;
    let Some(root) = doc.root() else {
        return Ok(DataNode::empty_map());
    };
    let mut wrapper = DataNode::empty_map();
    wrapper.map_insert(
        String::from(root.name().local_name()),
        xml_element_to_node(root),
    );
    Ok(wrapper)
}

fn xml_element_to_node(elem: &XElement) -> DataNode {
    let mut attrs: Vec<(String, DataNode)> = Vec::new();
    for attr in elem.attributes() {
        if attr.is_namespace_declaration() {
            continue;
        }
        let key = format!(
            "{}{}",
            FormatDefaults::XML_ATTR_PREFIX,
            attr.name().local_name()
        );
        attrs.push((key, infer_canonical_scalar(attr.value())));
    }

    let mut children: Vec<(String, DataNode)> = Vec::new();
    let mut text_buf = String::new();
    let mut has_element_child = false;
    for node in elem.nodes() {
        match node {
            XNode::Element(child) => {
                has_element_child = true;
                let cname = String::from(child.name().local_name());
                let cnode = xml_element_to_node(child);
                push_xml_child_entry(&mut children, cname, cnode);
            }
            XNode::Text(t) | XNode::CData(t) => text_buf.push_str(t),
            _ => {}
        }
    }

    if !has_element_child && attrs.is_empty() {
        if text_buf.is_empty() {
            return DataNode::String(String::new());
        }
        return infer_canonical_scalar(&text_buf);
    }

    let mut entries: Vec<(String, DataNode)> =
        Vec::with_capacity(attrs.len().saturating_add(children.len()).saturating_add(1));
    entries.extend(attrs);
    if !has_element_child && !text_buf.is_empty() {
        entries.push((
            String::from(FormatDefaults::XML_TEXT_KEY),
            infer_canonical_scalar(&text_buf),
        ));
    } else if has_element_child && !text_buf.trim().is_empty() {
        entries.push((
            String::from(FormatDefaults::XML_TEXT_KEY),
            infer_canonical_scalar(&text_buf),
        ));
    }
    entries.extend(children);
    DataNode::Map(entries)
}

fn push_xml_child_entry(entries: &mut Vec<(String, DataNode)>, key: String, val: DataNode) {
    if let Some((_, existing)) = entries.iter_mut().find(|(k, _)| k == &key) {
        let prev = core::mem::replace(existing, DataNode::Null);
        match prev {
            DataNode::Array(mut arr) => {
                arr.push(val);
                *existing = DataNode::Array(arr);
            }
            other => {
                let mut arr = Vec::with_capacity(2);
                arr.push(other);
                arr.push(val);
                *existing = DataNode::Array(arr);
            }
        }
    } else {
        entries.push((key, val));
    }
}

/// `DataNode` を XML テキストへシリアライズします（value 内 `\r` は `&#xD;` で保護）。
pub fn emit_node_to_xml(
    node: &DataNode,
    xml_root: &str,
    compact: bool,
    null_policy: NullPolicy,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let eol = eol_policy.resolve_str(detected);
    let (root_name, root_body) = match node {
        DataNode::Map(entries) if entries.len() == 1 => {
            if let Some((single_key, single_val)) = entries.first()
                && !single_key.starts_with(FormatDefaults::XML_ATTR_PREFIX)
                && single_key != FormatDefaults::XML_TEXT_KEY
                && is_simple_xml_name(single_key)
                && matches!(single_val, DataNode::Map(_))
            {
                (single_key.as_str(), single_val)
            } else {
                (xml_root, node)
            }
        }
        _ => (xml_root, node),
    };

    let settings = XmlWriterSettings::new()
        .with_indent(!compact)
        .with_new_line_chars(eol)
        .with_omit_xml_declaration(false);
    let mut writer = XmlWriter::with_settings(settings);
    writer
        .write_start_document()
        .map_err(|e| TextSampleError::ParseError(format!("XML 宣言出力エラー: {e}")))?;
    write_xml_node(&mut writer, root_name, root_body, null_policy, 0)?;
    writer
        .into_string()
        .map_err(|e| TextSampleError::ParseError(format!("XML 出力エラー: {e}")))
}

fn write_xml_node(
    writer: &mut XmlWriter,
    elem_name: &str,
    node: &DataNode,
    null_policy: NullPolicy,
    depth: usize,
) -> Result<(), TextSampleError> {
    if depth > SampleQuota::MAX_NESTING_DEPTH {
        return Err(TextSampleError::QuotaExceeded(format!(
            "XML 出力のネスト深さが上限 ({}) を超えました",
            SampleQuota::MAX_NESTING_DEPTH
        )));
    }
    let safe_name = sanitize_xml_name(elem_name);
    match node {
        DataNode::Null => match null_policy {
            NullPolicy::Skip => Ok(()),
            NullPolicy::Empty => {
                writer.write_start_element(&safe_name).map_err(|e| {
                    TextSampleError::ParseError(format!("XML 開始タグ出力エラー: {e}"))
                })?;
                writer.write_end_element().map_err(|e| {
                    TextSampleError::ParseError(format!("XML 終了タグ出力エラー: {e}"))
                })
            }
            NullPolicy::Error => Err(TextSampleError::NullNotAllowedInTarget(String::from(
                "XML 変換中に Null 値が検出されました (--null-policy error)",
            ))),
        },
        DataNode::Array(items) => {
            for item in items {
                write_xml_node(
                    writer,
                    &safe_name,
                    item,
                    null_policy,
                    depth.saturating_add(1),
                )?;
            }
            Ok(())
        }
        DataNode::Map(entries) => {
            writer
                .write_start_element(&safe_name)
                .map_err(|e| TextSampleError::ParseError(format!("XML 開始タグ出力エラー: {e}")))?;
            for (k, v) in entries {
                if let Some(attr_name) = k.strip_prefix(FormatDefaults::XML_ATTR_PREFIX) {
                    let val_str = match v {
                        DataNode::Null => match null_policy {
                            NullPolicy::Skip => continue,
                            NullPolicy::Empty => String::new(),
                            NullPolicy::Error => {
                                return Err(TextSampleError::NullNotAllowedInTarget(String::from(
                                    "XML 属性に Null 値は設定できません",
                                )));
                            }
                        },
                        other => other.to_raw_scalar_string().unwrap_or_default(),
                    };
                    let safe_attr = sanitize_xml_name(attr_name);
                    writer
                        .write_attribute_string(&safe_attr, &val_str)
                        .map_err(|e| {
                            TextSampleError::ParseError(format!("XML 属性出力エラー: {e}"))
                        })?;
                }
            }
            for (k, v) in entries {
                if k.starts_with(FormatDefaults::XML_ATTR_PREFIX) {
                    continue;
                }
                if k == FormatDefaults::XML_TEXT_KEY {
                    let text = v.to_raw_scalar_string().unwrap_or_default();
                    writer.write_string(&text).map_err(|e| {
                        TextSampleError::ParseError(format!("XML テキスト出力エラー: {e}"))
                    })?;
                } else {
                    write_xml_node(writer, k, v, null_policy, depth.saturating_add(1))?;
                }
            }
            writer
                .write_end_element()
                .map_err(|e| TextSampleError::ParseError(format!("XML 終了タグ出力エラー: {e}")))
        }
        other => {
            let text = other.to_raw_scalar_string().unwrap_or_default();
            writer
                .write_start_element(&safe_name)
                .map_err(|e| TextSampleError::ParseError(format!("XML 開始タグ出力エラー: {e}")))?;
            writer
                .write_string(&text)
                .map_err(|e| TextSampleError::ParseError(format!("XML テキスト出力エラー: {e}")))?;
            writer
                .write_end_element()
                .map_err(|e| TextSampleError::ParseError(format!("XML 終了タグ出力エラー: {e}")))
        }
    }
}

fn is_simple_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn sanitize_xml_name(raw: &str) -> String {
    if is_simple_xml_name(raw) {
        return String::from(raw);
    }
    let mut out = String::with_capacity(raw.len().saturating_add(1));
    let mut chars = raw.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => out.push(c),
        Some(c) if c.is_ascii_digit() => {
            out.push('_');
            out.push(c);
        }
        _ => out.push('_'),
    }
    for ch in chars {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

/// XML テキストを正規化します（`--value-eol preserve` 時は構造改行のみ変換し値改行と `&#xD;` を保護）。
pub fn normalize_xml(
    text: &str,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let settings = xml_reader_settings();
    let mut doc = XDocument::parse_lossless_with_settings(text, &settings)
        .map_err(|e| TextSampleError::ParseError(format!("XML 解析エラー: {e}")))?;
    if matches!(value_eol, ValueEolPolicy::Preserve) {
        return Ok(text_io::apply_doc_eol_to_structured(
            text,
            DataFormat::Xml,
            eol_policy,
        ));
    }
    let detected = text_io::detect_structural_eol(text, DataFormat::Xml).detected;
    let eol = eol_policy.resolve_str(detected);
    if let Some(root) = doc.root_mut() {
        apply_value_eol_to_xml_element(root, value_eol);
    }
    let writer_settings = XmlWriterSettings::new()
        .with_indent(true)
        .with_new_line_chars(eol)
        .with_omit_xml_declaration(doc.declaration().is_none());
    let mut writer = XmlWriter::with_settings(writer_settings);
    if let Some(decl) = doc.declaration() {
        let sa = decl.standalone.as_deref().map(|s| s == "yes");
        match sa {
            Some(flag) => writer
                .write_start_document_standalone(flag)
                .map_err(|e| TextSampleError::ParseError(format!("XML 宣言出力エラー: {e}")))?,
            None => writer
                .write_start_document()
                .map_err(|e| TextSampleError::ParseError(format!("XML 宣言出力エラー: {e}")))?,
        }
    }
    if let Some(root) = doc.root() {
        emit_xelement_to_writer(&mut writer, root)?;
    }
    writer
        .into_string()
        .map_err(|e| TextSampleError::ParseError(format!("XML 出力エラー: {e}")))
}

fn apply_value_eol_to_xml_element(root: &mut XElement, policy: ValueEolPolicy) {
    let mut stack: Vec<&mut XElement> = Vec::new();
    stack.push(root);
    while let Some(elem) = stack.pop() {
        for attr in elem.attributes_mut() {
            if !attr.is_namespace_declaration() {
                let updated = policy.apply_to_string(attr.value());
                attr.set_value(updated);
            }
        }
        let has_elem_child = elem.nodes().iter().any(|n| matches!(n, XNode::Element(_)));
        for node in elem.nodes_mut() {
            match node {
                XNode::Element(child) => stack.push(child),
                XNode::Text(t) | XNode::CData(t) => {
                    if !has_elem_child || !t.trim().is_empty() {
                        *t = policy.apply_to_string(t);
                    }
                }
                _ => {}
            }
        }
    }
}

fn emit_xelement_to_writer(writer: &mut XmlWriter, elem: &XElement) -> Result<(), TextSampleError> {
    enum Step<'a> {
        Enter(&'a XElement),
        Exit,
    }
    let mut stack: Vec<Step<'_>> = Vec::new();
    stack.push(Step::Enter(elem));
    while let Some(step) = stack.pop() {
        match step {
            Step::Exit => writer
                .write_end_element()
                .map_err(|e| TextSampleError::ParseError(format!("XML 終了タグ出力エラー: {e}")))?,
            Step::Enter(cur) => {
                writer
                    .write_start_element(cur.name().local_name())
                    .map_err(|e| {
                        TextSampleError::ParseError(format!("XML 開始タグ出力エラー: {e}"))
                    })?;
                for attr in cur.attributes() {
                    if !attr.is_namespace_declaration() {
                        let attr_name: &str = attr.name().local_name();
                        writer
                            .write_attribute_string(attr_name, attr.value())
                            .map_err(|e| {
                                TextSampleError::ParseError(format!("XML 属性出力エラー: {e}"))
                            })?;
                    }
                }
                stack.push(Step::Exit);
                let mut rev_children: Vec<&XElement> = Vec::new();
                for n in cur.nodes() {
                    match n {
                        XNode::Element(c) => rev_children.push(c),
                        XNode::Text(t) => {
                            if cur.nodes().iter().all(|x| !matches!(x, XNode::Element(_)))
                                || !t.trim().is_empty()
                            {
                                writer.write_string(t).map_err(|e| {
                                    TextSampleError::ParseError(format!(
                                        "XML テキスト出力エラー: {e}"
                                    ))
                                })?;
                            }
                        }
                        XNode::CData(c) => writer.write_cdata(c).map_err(|e| {
                            TextSampleError::ParseError(format!("XML CDATA 出力エラー: {e}"))
                        })?,
                        XNode::Comment(cm) => writer.write_comment(cm).map_err(|e| {
                            TextSampleError::ParseError(format!("XML コメント出力エラー: {e}"))
                        })?,
                        _ => {}
                    }
                }
                for child in rev_children.into_iter().rev() {
                    stack.push(Step::Enter(child));
                }
            }
        }
    }
    Ok(())
}

/// CSV テキストを `DataNode::Array` へ変換します（`unflatten` でドット列名をネスト復元）。
pub fn parse_csv_to_node(text: &str, unflatten: bool) -> Result<DataNode, TextSampleError> {
    let opts = CsvOptions::new().with_has_headers(true);
    let mut reader = CsvReader::from_str_slice(text, opts);
    let headers: CsvRecord = match reader
        .headers()
        .map_err(|e| TextSampleError::ParseError(format!("CSV ヘッダ解析エラー: {e}")))?
    {
        Some(h) => h.clone(),
        None => return Ok(DataNode::Array(Vec::new())),
    };
    let mut rows: Vec<DataNode> = Vec::new();
    while let Some(rec) = reader
        .read_record()
        .map_err(|e| TextSampleError::ParseError(format!("CSV レコード解析エラー: {e}")))?
    {
        if unflatten {
            let mut pairs: Vec<(String, String)> = Vec::with_capacity(headers.len());
            for (idx, h) in headers.iter().enumerate() {
                let v = rec.get(idx).unwrap_or("");
                pairs.push((h.clone(), String::from(v)));
            }
            rows.push(unflatten_pairs_to_node(&pairs)?);
        } else {
            let mut entries: Vec<(String, DataNode)> = Vec::with_capacity(headers.len());
            for (idx, h) in headers.iter().enumerate() {
                let v = rec.get(idx).unwrap_or("");
                entries.push((h.clone(), infer_canonical_scalar(v)));
            }
            rows.push(DataNode::Map(entries));
        }
    }
    Ok(DataNode::Array(rows))
}

/// `DataNode` を CSV テキストへシリアライズします（ネスト構造はドット区切り列名へフラット展開）。
pub fn emit_node_to_csv(
    node: &DataNode,
    eol_policy: DocEolPolicy,
    detected: DetectedEol,
) -> Result<String, TextSampleError> {
    let (headers, rows) = table_nodes_to_csv_data(node)?;
    if headers.is_empty() {
        return Ok(String::new());
    }
    let write_crlf = match eol_policy {
        DocEolPolicy::Lf => false,
        DocEolPolicy::Crlf => true,
        DocEolPolicy::Preserve => matches!(detected, DetectedEol::Crlf),
    };
    let opts = CsvOptions::new().with_write_crlf(write_crlf);
    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let row_vecs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let row_refs: Vec<&[&str]> = row_vecs.iter().map(Vec::as_slice).collect();
    let rendered = CsvWriter::<Vec<u8>>::write_to_string(opts, Some(&header_refs), &row_refs)
        .map_err(|e| TextSampleError::ParseError(format!("CSV 出力エラー: {e}")))?;
    if matches!(eol_policy, DocEolPolicy::Preserve) && matches!(detected, DetectedEol::Cr) {
        Ok(text_io::rewrite_structural_eol(
            &rendered,
            DataFormat::Csv,
            "\r",
        ))
    } else {
        Ok(rendered)
    }
}

/// CSV テキストを 2 軸独立で正規化します（クォート内改行とレコード改行を完全分離）。
pub fn normalize_csv(
    text: &str,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let opts = CsvOptions::new().with_has_headers(true);
    let mut reader = CsvReader::from_str_slice(text, opts);
    let _ = reader
        .headers()
        .map_err(|e| TextSampleError::ParseError(format!("CSV ヘッダ検証エラー: {e}")))?;
    while reader
        .read_record()
        .map_err(|e| TextSampleError::ParseError(format!("CSV レコード検証エラー: {e}")))?
        .is_some()
    {}
    Ok(text_io::normalize_csv_two_axes(text, eol_policy, value_eol))
}

/// KeyValue テキストを `DataNode::Map` へ変換します（ドット区切りキーはネスト復元）。
pub fn parse_kv_to_node(text: &str, path_hint: Option<&str>) -> Result<DataNode, TextSampleError> {
    let flavor = detect_kv_format(path_hint, text);
    let doc = KeyValueDocument::parse_with_format(text, flavor)
        .map_err(|e| TextSampleError::ParseError(format!("KeyValue 解析エラー: {e}")))?;
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (k, v) in doc.entries(None) {
        pairs.push((String::from(k), String::from(v)));
    }
    for sec in doc.sections() {
        for (k, v) in doc.entries(Some(sec)) {
            pairs.push((format!("{sec}.{k}"), String::from(v)));
        }
    }
    unflatten_pairs_to_node(&pairs)
}

/// `DataNode` を KeyValue（Java `.properties` 互換エスケープ）テキストへシリアライズします。
pub fn emit_node_to_kv(node: &DataNode, eol_policy: DocEolPolicy, detected: DetectedEol) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    flatten_node_to_pairs(node, "", &mut pairs);
    let mut doc = KeyValueDocument::new(KeyValueFormat::Properties);
    for (k, v) in pairs {
        doc.set(&k, &v);
    }
    let rendered = doc.to_text();
    let eol = eol_policy.resolve_str(detected);
    text_io::rewrite_structural_eol(&rendered, DataFormat::KeyValue, eol)
}

/// KeyValue に対してコメント・空行・改行を保持した無損失 `set` を実行します。
pub fn set_kv_lossless(
    text: &str,
    path_hint: Option<&str>,
    path: &DotPath,
    value: &DataNode,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let flavor = detect_kv_format(path_hint, text);
    let mut doc = KeyValueDocument::parse_with_format(text, flavor)
        .map_err(|e| TextSampleError::ParseError(format!("KeyValue 無損失解析エラー: {e}")))?;
    let raw_val = value.to_raw_scalar_string().ok_or_else(|| {
        TextSampleError::TypeConversionError(String::from(
            "KeyValue の値にはスカラー型のみ設定できます",
        ))
    })?;
    let converted = value_eol.apply_to_string(&raw_val);
    if matches!(flavor, KeyValueFormat::Ini) && path.segments().len() >= 2 {
        if let Some((sec_seg, rest)) = path.segments().split_first() {
            let sec = sec_seg.as_key_string();
            let key_parts: Vec<String> = rest.iter().map(|s| s.as_key_string()).collect();
            let key = key_parts.join(".");
            doc.set_in_section(&sec, &key, &converted);
        }
    } else {
        doc.set(&path.to_kv_key(), &converted);
    }
    let rendered = doc.to_text();
    Ok(text_io::apply_doc_eol_to_structured(
        &rendered,
        DataFormat::KeyValue,
        eol_policy,
    ))
}

/// KeyValue テキストを正規化します。
pub fn normalize_kv(
    text: &str,
    path_hint: Option<&str>,
    eol_policy: DocEolPolicy,
    value_eol: ValueEolPolicy,
) -> Result<String, TextSampleError> {
    let flavor = detect_kv_format(path_hint, text);
    let mut doc = KeyValueDocument::parse_with_format(text, flavor)
        .map_err(|e| TextSampleError::ParseError(format!("KeyValue 解析エラー: {e}")))?;
    if matches!(value_eol, ValueEolPolicy::Preserve) {
        return Ok(text_io::apply_doc_eol_to_structured(
            text,
            DataFormat::KeyValue,
            eol_policy,
        ));
    }
    let global_updates: Vec<(String, String)> = doc
        .entries(None)
        .into_iter()
        .map(|(k, v)| (String::from(k), value_eol.apply_to_string(v)))
        .collect();
    for (k, v) in global_updates {
        doc.set(&k, &v);
    }
    let sec_names: Vec<String> = doc.sections().into_iter().map(String::from).collect();
    for sec in sec_names {
        let sec_updates: Vec<(String, String)> = doc
            .entries(Some(&sec))
            .into_iter()
            .map(|(k, v)| (String::from(k), value_eol.apply_to_string(v)))
            .collect();
        for (k, v) in sec_updates {
            doc.set_in_section(&sec, &k, &v);
        }
    }
    let rendered = doc.to_text();
    Ok(text_io::apply_doc_eol_to_structured(
        &rendered,
        DataFormat::KeyValue,
        eol_policy,
    ))
}

/// ヘルパー: 要素に属性を安全に追加（公開型検証用）
#[allow(dead_code)]
pub fn push_attr(elem: &mut XElement, name: &str, value: &str) {
    elem.add_attribute(XAttribute::new(XName::local(name), value));
}
