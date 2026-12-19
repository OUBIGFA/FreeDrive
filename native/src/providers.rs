//! Unified Rclone + OpenList storage preset catalog aligned with upstream NetMount.
use crate::i18n::{self, Lang};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::OnceLock,
};

#[derive(Clone, Debug)]
pub struct StoragePreset {
    pub engine: String,
    pub key: String,
    pub label: String,
    pub display_label: String,
    pub description: String,
    pub search_haystack: String,
    pub schema: Value,
}

#[derive(Clone, Debug)]
pub struct ProviderField {
    pub name: String,
    pub kind: String,
    pub default: String,
    pub help: String,
    pub required: bool,
    pub advanced: bool,
    pub hidden_default: bool,
    pub secret: bool,
    pub fixed_select: bool,
    pub choices: Vec<(String, String, String)>,
    pub provider: String,
}

struct LocaleEntry {
    zh_cn: &'static str,
    en: &'static str,
    zh_tw: &'static str,
    desc_zh_cn: &'static str,
    desc_en: &'static str,
    desc_zh_tw: &'static str,
}

static PROVIDER_LOCALES: OnceLock<HashMap<&'static str, LocaleEntry>> = OnceLock::new();

// Internal OpenList common options managed automatically by FreeDrive unless advanced mode is enabled.
const OPENLIST_HIDDEN_COMMON: &[&str] = &[
    "mount_path",
    "order",
    "webdav_policy",
    "web_proxy",
    "remark",
    "order_by",
    "order_direction",
    "enable_sign",
    "cache_expiration",
    "down_proxy_url",
    "extract_folder",
    "disable_index",
    "disable_proxy_sign",
    "custom_cache_policies",
    "disable_disk_usage",
    "enable_direct_upload",
];

// Mirrors upstream NetMount's default hidden list (uppercase = OpenList, lowercase = Rclone).
const UNNEEDED_STORAGES: &[&str] = &[
    "Virtual", "Crypt", "Alias", "FTP", "Chunk", "WebDav", "UrlTree", "Local", "onedrive",
];

// Mirrors upstream NetMount's popularity weighting so mainstream cloud drives appear first.
const WEIGHT_RULES: &[(&str, f32)] = &[
    ("115", 4.0),
    ("139", 4.5),
    ("189", 4.5),
    ("openlist", 3.5),
    ("aliyundrive", 5.0),
    ("baidunetdisk", 5.0),
    ("baiduphoto", 1.0),
    ("cloudreve", 3.0),
    ("feijipan", 2.5),
    ("googledrive", 5.5),
    ("lanzou", 4.0),
    ("pikpak", 3.5),
    ("quark", 3.0),
    ("s3", 6.0),
    ("smb", 3.5),
    ("sftp", 3.2),
    ("local", 3.0),
    ("uc", 2.0),
    ("webdav", 4.0),
    ("weiyun", 6.0),
    ("yandexdisk", 2.0),
    ("mega", 3.0),
    ("yandex", 2.0),
    ("box", 3.3),
    ("ftp", 2.0),
    ("onedrive", 6.0),
    ("dropbox", 4.4),
    ("123pan", 4.0),
    ("vercelblob", 5.0),
];

fn locales() -> &'static HashMap<&'static str, LocaleEntry> {
    PROVIDER_LOCALES.get_or_init(|| {
        include_str!("../locales/providers.tsv")
            .lines()
            .filter_map(|line| {
                let mut parts = line.split('\t');
                let id = parts.next()?;
                if id.is_empty() {
                    return None;
                }
                Some((
                    id,
                    LocaleEntry {
                        zh_cn: parts.next().unwrap_or(""),
                        en: parts.next().unwrap_or(""),
                        zh_tw: parts.next().unwrap_or(""),
                        desc_zh_cn: parts.next().unwrap_or(""),
                        desc_en: parts.next().unwrap_or(""),
                        desc_zh_tw: parts.next().unwrap_or(""),
                    },
                ))
            })
            .collect()
    })
}

pub fn normalize_storage_id(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn lookup_locale(key: &str, fallback: &str) -> Option<&'static LocaleEntry> {
    let table = locales();
    let normalized = normalize_storage_id(key);
    if let Some(entry) = table.get(normalized.as_str()) {
        return Some(entry);
    }
    let fallback_norm = normalize_storage_id(fallback);
    if fallback_norm != normalized {
        return table.get(fallback_norm.as_str());
    }
    None
}

pub fn storage_display_name(key: &str) -> String {
    localized_label(key, key, i18n::current_lang())
}

pub fn localized_label(key: &str, fallback: &str, lang: Lang) -> String {
    if let Some(entry) = lookup_locale(key, fallback) {
        let text = match lang {
            Lang::ZhCn => entry.zh_cn,
            Lang::En => entry.en,
            Lang::ZhTw => entry.zh_tw,
        };
        if !text.is_empty() {
            return text.to_string();
        }
    }
    if !fallback.is_empty() {
        fallback.to_string()
    } else {
        key.to_string()
    }
}

pub fn localized_description(key: &str, fallback: &str, raw_desc: &str, lang: Lang) -> String {
    if let Some(entry) = lookup_locale(key, fallback) {
        let text = match lang {
            Lang::ZhCn => entry.desc_zh_cn,
            Lang::En => entry.desc_en,
            Lang::ZhTw => entry.desc_zh_tw,
        };
        if !text.is_empty() {
            return text.to_string();
        }
    }
    raw_desc.to_string()
}

fn build_search_haystack(key: &str, fallback: &str, engine: &str) -> String {
    let mut parts = vec![key.to_string(), fallback.to_string(), engine.to_string()];
    if let Some(entry) = lookup_locale(key, fallback) {
        parts.push(entry.zh_cn.to_string());
        parts.push(entry.en.to_string());
        parts.push(entry.zh_tw.to_string());
    }
    // Add common Chinese alias terms so users searching "微软" or "谷歌" still find OneDrive/Google Drive.
    let lower = key.to_lowercase();
    if lower.contains("onedrive") {
        parts.push("微软 世纪互联 microsoft".into());
    } else if lower.contains("google") || lower == "drive" {
        parts.push("谷歌".into());
    } else if lower.contains("aliyun") {
        parts.push("阿里".into());
    } else if lower.contains("baidu") {
        parts.push("百度".into());
    } else if lower.contains("quark") {
        parts.push("夸克".into());
    } else if lower.contains("189") {
        parts.push("电信 天翼".into());
    } else if lower.contains("139") {
        parts.push("移动 彩云".into());
    } else if lower.contains("weiyun") {
        parts.push("腾讯 微云".into());
    }
    parts.join(" ").to_lowercase()
}

fn weight_of(key: &str) -> f32 {
    let mut remaining = key.to_lowercase();
    let mut total = 0.0f32;
    for (token, weight) in WEIGHT_RULES {
        if remaining.contains(token) {
            total += *weight;
            remaining = remaining.replacen(token, "", 1);
        }
    }
    total
}

/// Normalizes OpenList `/api/admin/driver/list` payloads (object-map or array).
pub fn normalize_openlist_drivers(data: &Value) -> Vec<(String, String, Value)> {
    if let Some(map) = data.as_object() {
        let mut list: Vec<_> = map
            .iter()
            .filter(|(_, value)| value.is_object())
            .map(|(key, value)| {
                let config_name = value["config"]["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(key)
                    .to_string();
                (key.clone(), config_name, value.clone())
            })
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    } else if let Some(items) = data.as_array() {
        items
            .iter()
            .filter(|value| value.is_object())
            .filter_map(|value| {
                let key = value["name"]
                    .as_str()
                    .or_else(|| value["config"]["name"].as_str())?
                    .to_string();
                let config_name = value["config"]["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&key)
                    .to_string();
                Some((key, config_name, value.clone()))
            })
            .collect()
    } else {
        Vec::new()
    }
}

pub fn build_catalog(
    rclone_data: Option<&Value>,
    openlist_data: Option<&Value>,
    lang: Lang,
    engine_filter: &str,
    show_all: bool,
) -> Vec<StoragePreset> {
    let mut raw = Vec::new();
    let openlist_drivers = openlist_data
        .map(normalize_openlist_drivers)
        .unwrap_or_default();
    let has_openlist_onedrive = openlist_drivers
        .iter()
        .any(|(key, _, _)| key.eq_ignore_ascii_case("onedrive"));
    let has_rclone_local = rclone_data
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|p| p["Prefix"].as_str() == Some("local")));

    if engine_filter == "all" || engine_filter == "openlist" {
        for (key, config_name, schema) in openlist_drivers {
            if !show_all
                && engine_filter == "all"
                && UNNEEDED_STORAGES.contains(&key.as_str())
                && (key != "Local" || has_rclone_local)
            {
                continue;
            }
            let label = localized_label(&key, &config_name, lang);
            let description = localized_description(&key, &config_name, "", lang);
            let search_haystack = build_search_haystack(&key, &config_name, "openlist");
            raw.push(StoragePreset {
                engine: "openlist".into(),
                key,
                display_label: label.clone(),
                label,
                description,
                search_haystack,
                schema,
            });
        }
    }

    if engine_filter == "all" || engine_filter == "rclone" {
        for provider in rclone_data.and_then(Value::as_array).into_iter().flatten() {
            let Some(key) = provider["Prefix"].as_str() else {
                continue;
            };
            if !show_all
                && engine_filter == "all"
                && UNNEEDED_STORAGES.contains(&key)
                && (key != "onedrive" || has_openlist_onedrive)
            {
                continue;
            }
            let raw_name = provider["Name"].as_str().unwrap_or(key);
            let raw_desc = provider["Description"].as_str().unwrap_or("");
            let label = localized_label(key, raw_name, lang);
            let description = localized_description(key, raw_name, raw_desc, lang);
            let search_haystack = build_search_haystack(key, raw_name, "rclone");
            raw.push(StoragePreset {
                engine: "rclone".into(),
                key: key.into(),
                display_label: label.clone(),
                label,
                description,
                search_haystack,
                schema: provider.clone(),
            });
        }
    }

    raw.sort_by(|a, b| {
        weight_of(&b.key)
            .total_cmp(&weight_of(&a.key))
            .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            .then_with(|| a.engine.cmp(&b.engine))
            .then_with(|| a.key.cmp(&b.key))
    });

    if !show_all && engine_filter == "all" {
        let mut seen = BTreeSet::new();
        raw.retain(|item| seen.insert(item.label.to_lowercase()));
    } else {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for item in &raw {
            *counts.entry(item.label.to_lowercase()).or_default() += 1;
        }
        for item in &mut raw {
            if counts.get(&item.label.to_lowercase()).copied().unwrap_or(0) > 1 {
                let engine_tag = if item.engine == "openlist" {
                    "OpenList"
                } else {
                    "Rclone"
                };
                item.display_label = format!("{} ({engine_tag})", item.label);
            }
        }
    }

    raw
}

pub fn find_provider_schema(
    providers: &BTreeMap<String, Value>,
    engine: &str,
    kind: &str,
) -> Value {
    let Some(data) = providers.get(engine) else {
        return Value::Null;
    };
    if engine == "rclone" {
        data.as_array()
            .into_iter()
            .flatten()
            .find(|p| p["Prefix"].as_str() == Some(kind))
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        normalize_openlist_drivers(data)
            .into_iter()
            .find(|(key, _, _)| key == kind)
            .map(|(_, _, schema)| schema)
            .unwrap_or(Value::Null)
    }
}

pub fn preset_tip(engine: &str, kind: &str) -> Option<&'static str> {
    let lower = kind.to_lowercase();
    if engine == "openlist" && lower == "onedrive" {
        return Some(i18n::tr(
            "OneDrive（OpenList）提示：选择区域（国际版选 global，世纪互联选 cn），填写 refresh_token 即可连接；保持“使用在线 API”开启时通常无需自建应用",
        ));
    }
    if engine == "rclone" && lower == "onedrive" {
        return Some(i18n::tr(
            "OneDrive（Rclone）提示：client_id 与 client_secret 可留空，点击“保存存储”后会引导完成微软账号网页授权",
        ));
    }
    if lower.contains("baidunetdisk") {
        return Some(i18n::tr(
            "百度网盘提示：请填写完整的 refresh_token（不是 access_token），并确认回调地址配置正确",
        ));
    }
    if lower.contains("webdav") {
        return Some(i18n::tr(
            "WebDAV 提示：在服务器地址中带上子路径即可只挂载该目录，例如 https://server/dav/folder",
        ));
    }
    None
}

pub fn value_text(value: &Value) -> String {
    value.as_str().map(String::from).unwrap_or_else(|| {
        if value.is_null() {
            String::new()
        } else {
            value.to_string()
        }
    })
}

pub fn typed_value(text: &str, kind: &str) -> Value {
    match kind {
        "bool" => json!(text.eq_ignore_ascii_case("true")),
        "int" | "number" => text
            .parse::<f64>()
            .map(|v| {
                if v.fract() == 0.0 && v >= i64::MIN as f64 && v <= i64::MAX as f64 {
                    json!(v as i64)
                } else {
                    json!(v)
                }
            })
            .unwrap_or_else(|_| json!(text)),
        _ => json!(text),
    }
}

pub fn field_list(engine: &str, kind: &str, provider: &Value) -> Vec<ProviderField> {
    if engine == "rclone" {
        provider["Options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|option| {
                let name = option["Name"].as_str().unwrap_or("").to_string();
                let mut advanced = option["Advanced"] == true;
                if kind == "s3" && name == "force_path_style" {
                    advanced = false;
                }
                if kind == "compress"
                    && matches!(
                        name.as_str(),
                        "remote" | "compression_mode" | "compression_level"
                    )
                {
                    advanced = false;
                }
                let default = option["ValueStr"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| value_text(&option["Default"]));
                let choices = option["Examples"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|example| {
                        let val = value_text(&example["Value"]);
                        let help = example["Help"].as_str().unwrap_or("");
                        let label = if help.is_empty() || help == val {
                            val.clone()
                        } else {
                            let first_line = help.lines().next().unwrap_or(help).trim();
                            format!("{val} — {first_line}")
                        };
                        let provider_filter = example["Provider"].as_str().unwrap_or("").into();
                        (val, label, provider_filter)
                    })
                    .collect();
                ProviderField {
                    name,
                    kind: option["Type"].as_str().unwrap_or("string").into(),
                    default,
                    help: option["Help"].as_str().unwrap_or("").into(),
                    required: option["Required"] == true,
                    advanced,
                    hidden_default: false,
                    secret: option["IsPassword"] == true,
                    fixed_select: false,
                    choices,
                    provider: option["Provider"].as_str().unwrap_or("").into(),
                }
            })
            .collect()
    } else {
        let mut fields = Vec::new();
        for group in ["common", "additional"] {
            for option in provider[group].as_array().into_iter().flatten() {
                let raw_name = option["name"].as_str().unwrap_or("");
                let is_additional = group == "additional";
                let is_hidden = OPENLIST_HIDDEN_COMMON.contains(&raw_name);
                let mut default = value_text(&option["default"]);
                match raw_name {
                    "webdav_policy" => default = "native_proxy".into(),
                    "cache_expiration" => default = "0".into(),
                    "disable_disk_usage" | "disable_index" | "enable_sign" => {
                        default = "false".into();
                    }
                    _ => {}
                }
                let kind_str = option["type"].as_str().unwrap_or("string");
                let choices: Vec<_> = option["options"]
                    .as_str()
                    .map(|raw| {
                        raw.split(',')
                            .map(str::trim)
                            .filter(|item| !item.is_empty())
                            .map(|item| (item.to_string(), item.to_string(), String::new()))
                            .collect()
                    })
                    .unwrap_or_default();
                if kind_str == "select" && default.is_empty() && !choices.is_empty() {
                    default = choices[0].0.clone();
                }
                fields.push(ProviderField {
                    name: if is_additional {
                        format!("addition.{raw_name}")
                    } else {
                        raw_name.to_string()
                    },
                    kind: kind_str.into(),
                    default,
                    help: option["help"].as_str().unwrap_or("").into(),
                    required: option["required"] == true && !is_hidden,
                    advanced: is_hidden,
                    hidden_default: is_hidden,
                    secret: raw_name.contains("password")
                        || raw_name.contains("secret")
                        || raw_name.contains("cookie"),
                    fixed_select: kind_str == "select" && !choices.is_empty(),
                    choices,
                    provider: String::new(),
                });
            }
        }
        fields
    }
}

/// Populates schema defaults (especially OpenList hidden common & addition fields) without overwriting user values.
pub fn apply_schema_defaults(
    engine: &str,
    kind: &str,
    schema: &Value,
    fields: &mut BTreeMap<String, String>,
    params: &mut Value,
) {
    if !params.is_object() {
        *params = json!({});
    }
    for field in field_list(engine, kind, schema) {
        if field.name == "mount_path" || field.name == "type" {
            continue;
        }
        let current = fields
            .entry(field.name.clone())
            .or_insert_with(|| field.default.clone())
            .clone();
        if !current.is_empty() || field.hidden_default || field.kind == "bool" {
            let typed = typed_value(&current, &field.kind);
            if let Some(key) = field.name.strip_prefix("addition.") {
                if !params["addition"].is_object() {
                    params["addition"] = json!({});
                }
                if params["addition"].get(key).is_none() {
                    params["addition"][key] = typed;
                }
            } else if params.get(&field.name).is_none() {
                params[&field.name] = typed;
            }
        }
    }
    if engine == "openlist" {
        if params.get("webdav_policy").is_none() {
            params["webdav_policy"] = json!("native_proxy");
        }
        if params.get("cache_expiration").is_none() {
            params["cache_expiration"] = json!(0);
        }
        if !params["addition"].is_object() {
            params["addition"] = json!({});
        }
    }
}

pub fn matches_provider_filter(filter: &str, selected_provider: &str) -> bool {
    if filter.is_empty() || selected_provider.is_empty() {
        return true;
    }
    let invert = filter.starts_with('!');
    let found = filter
        .trim_start_matches('!')
        .split(',')
        .any(|item| item == selected_provider);
    found != invert
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rclone() -> Value {
        json!([
            {"Prefix": "local", "Name": "local", "Description": "Local Disk", "Options": []},
            {"Prefix": "webdav", "Name": "webdav", "Description": "WebDAV", "Options": []},
            {"Prefix": "s3", "Name": "s3", "Description": "Amazon S3", "Options": [
                {"Name": "force_path_style", "Type": "bool", "Advanced": true, "Default": false}
            ]},
            {"Prefix": "onedrive", "Name": "onedrive", "Description": "Microsoft OneDrive", "Options": []},
            {"Prefix": "ftp", "Name": "ftp", "Description": "FTP", "Options": []}
        ])
    }

    fn sample_openlist() -> Value {
        json!({
            "Onedrive": {
                "config": {"name": "Onedrive"},
                "common": [
                    {"name": "mount_path", "type": "string", "required": true, "default": ""},
                    {"name": "cache_expiration", "type": "number", "required": true, "default": "30"},
                    {"name": "webdav_policy", "type": "select", "required": true, "default": "302_redirect"},
                    {"name": "disable_index", "type": "bool", "required": true, "default": "false"},
                    {"name": "enable_sign", "type": "bool", "required": true, "default": "false"}
                ],
                "additional": [
                    {"name": "root_folder_path", "type": "string", "required": true, "default": "/"},
                    {"name": "region", "type": "select", "required": true, "default": "global", "options": "global,cn,us,de"},
                    {"name": "refresh_token", "type": "string", "required": true, "default": ""}
                ]
            },
            "BaiduNetdisk": {"config": {"name": "BaiduNetdisk"}, "common": [], "additional": []},
            "AliyundriveOpen": {"config": {"name": "AliyundriveOpen"}, "common": [], "additional": []},
            "Quark": {"config": {"name": "Quark"}, "common": [], "additional": []},
            "Virtual": {"config": {"name": "Virtual"}, "common": [], "additional": []},
            "Local": {"config": {"name": "Local"}, "common": [], "additional": []}
        })
    }

    #[test]
    fn catalog_merges_and_weights_cloud_presets_like_upstream() {
        let catalog = build_catalog(
            Some(&sample_rclone()),
            Some(&sample_openlist()),
            Lang::ZhCn,
            "all",
            false,
        );
        let keys: Vec<_> = catalog
            .iter()
            .map(|p| (p.engine.as_str(), p.key.as_str(), p.label.as_str()))
            .collect();
        assert!(
            keys.iter()
                .any(|&(e, k, l)| e == "openlist" && k == "Onedrive" && l == "OneDrive")
        );
        assert!(
            keys.iter()
                .any(|&(e, k, l)| e == "openlist" && k == "BaiduNetdisk" && l == "百度网盘")
        );
        assert!(
            keys.iter().any(|&(e, k, l)| e == "openlist"
                && k == "AliyundriveOpen"
                && l == "阿里云盘 Open")
        );
        assert!(
            keys.iter()
                .any(|&(e, k, l)| e == "openlist" && k == "Quark" && l == "夸克网盘")
        );
        assert!(
            keys.iter()
                .any(|&(e, k, l)| e == "rclone" && k == "webdav" && l == "WebDAV")
        );
        assert!(
            keys.iter()
                .any(|&(e, k, l)| e == "rclone" && k == "local" && l == "本地存储")
        );
        // Hidden meta/duplicate providers excluded from default view.
        assert!(
            !keys
                .iter()
                .any(|&(_, k, _)| k == "Virtual" || k == "onedrive" || k == "Local")
        );
        // Top-weighted providers (OneDrive / S3) appear before lower-weighted FTP.
        let onedrive_pos = keys.iter().position(|&(_, k, _)| k == "Onedrive").unwrap();
        let ftp_pos = keys.iter().position(|&(_, k, _)| k == "ftp").unwrap();
        assert!(onedrive_pos < ftp_pos);
    }

    #[test]
    fn show_all_exposes_both_onedrive_engines_with_disambiguated_labels() {
        let catalog = build_catalog(
            Some(&sample_rclone()),
            Some(&sample_openlist()),
            Lang::ZhCn,
            "all",
            true,
        );
        let onedrives: Vec<_> = catalog
            .iter()
            .filter(|p| p.key.eq_ignore_ascii_case("onedrive"))
            .map(|p| (p.engine.as_str(), p.display_label.as_str()))
            .collect();
        assert_eq!(
            onedrives,
            vec![
                ("openlist", "OneDrive (OpenList)"),
                ("rclone", "OneDrive (Rclone)"),
            ]
        );
    }

    #[test]
    fn rclone_onedrive_remains_available_when_openlist_is_offline() {
        let catalog = build_catalog(Some(&sample_rclone()), None, Lang::ZhCn, "all", false);
        assert!(
            catalog
                .iter()
                .any(|p| p.engine == "rclone" && p.key == "onedrive" && p.label == "OneDrive")
        );
    }

    #[test]
    fn openlist_hidden_common_fields_do_not_block_required_validation_and_get_defaults() {
        let schema = &sample_openlist()["Onedrive"];
        let fields = field_list("openlist", "Onedrive", schema);
        let required_names: Vec<_> = fields
            .iter()
            .filter(|f| f.required)
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(
            required_names,
            vec![
                "addition.root_folder_path",
                "addition.region",
                "addition.refresh_token"
            ]
        );
        let mut map = BTreeMap::new();
        let mut params = json!({});
        apply_schema_defaults("openlist", "Onedrive", schema, &mut map, &mut params);
        assert_eq!(params["webdav_policy"], json!("native_proxy"));
        assert_eq!(params["cache_expiration"], json!(0));
        assert_eq!(params["addition"]["root_folder_path"], json!("/"));
        assert_eq!(params["addition"]["region"], json!("global"));
    }
}
