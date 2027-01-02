use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct PriceRate {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub priority_multiplier: Option<f64>,
    pub ultrafast_multiplier: Option<f64>,
    pub ultrafast_regular_multiplier: Option<f64>,
    pub ultrafast_promotion_ends_at: Option<String>,
    pub price_change: Option<PriceChange>,
}

impl Default for PriceRate {
    fn default() -> Self {
        Self {
            input: 0.0,
            output: 0.0,
            cache_read: 0.0,
            cache_write: 0.0,
            priority_multiplier: None,
            ultrafast_multiplier: None,
            ultrafast_regular_multiplier: None,
            ultrafast_promotion_ends_at: None,
            price_change: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PriceChange {
    pub at_ms: i64,
    pub input: Option<f64>,
    pub output: Option<f64>,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
}

impl PriceRate {
    pub fn zero() -> Self {
        Self::default()
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let num = |k: &str| obj.get(k).and_then(|x| x.as_f64());
        let price_change = obj.get("price_change").and_then(|pc| {
            let pco = pc.as_object()?;
            let at_str = pco.get("at")?.as_str()?;
            let at_ms = chrono::DateTime::parse_from_rfc3339(at_str)
                .ok()?
                .timestamp_millis();
            Some(PriceChange {
                at_ms,
                input: pco.get("input").and_then(|x| x.as_f64()),
                output: pco.get("output").and_then(|x| x.as_f64()),
                cache_read: pco.get("cache_read").and_then(|x| x.as_f64()),
                cache_write: pco.get("cache_write").and_then(|x| x.as_f64()),
            })
        });
        Some(Self {
            input: num("input").unwrap_or(0.0),
            output: num("output").unwrap_or(0.0),
            cache_read: num("cache_read").unwrap_or(0.0),
            cache_write: num("cache_write").unwrap_or(0.0),
            priority_multiplier: num("priority_multiplier"),
            ultrafast_multiplier: num("ultrafast_multiplier"),
            ultrafast_regular_multiplier: num("ultrafast_regular_multiplier"),
            ultrafast_promotion_ends_at: obj
                .get("ultrafast_promotion_ends_at")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string()),
            price_change,
        })
    }

    pub fn has_positive_rate(&self) -> bool {
        self.input > 0.0 || self.output > 0.0 || self.cache_read > 0.0 || self.cache_write > 0.0
    }
}

pub struct CuratedTable {
    pub exact: HashMap<String, PriceRate>,
    pub exact_sorted_keys: Vec<String>,
    pub source_exact: HashMap<String, HashMap<String, PriceRate>>,
    pub alias: HashMap<String, String>,
    pub fuzzy: Vec<FuzzyEntry>,
    pub price_change_times: Vec<i64>,
}

pub struct FuzzyEntry {
    pub needle: String,
    pub ref_key: String,
    pub allows_healthcare: bool,
}

impl CuratedTable {
    pub fn from_json(raw: &Value) -> Self {
        let mut exact = HashMap::new();
        let mut price_change_times_set = Vec::new();
        if let Some(m) = raw.get("exact").and_then(|v| v.as_object()) {
            for (k, v) in m {
                if let Some(rate) = PriceRate::from_json(v) {
                    if let Some(pc) = &rate.price_change {
                        if !price_change_times_set.contains(&pc.at_ms) {
                            price_change_times_set.push(pc.at_ms);
                        }
                    }
                    exact.insert(k.clone(), rate);
                }
            }
        }
        let mut exact_sorted_keys: Vec<String> = exact.keys().cloned().collect();
        exact_sorted_keys.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

        let mut source_exact = HashMap::new();
        if let Some(sm) = raw.get("source_exact").and_then(|v| v.as_object()) {
            for (src, inner) in sm {
                if let Some(im) = inner.as_object() {
                    let mut map = HashMap::new();
                    for (k, v) in im {
                        if let Some(rate) = PriceRate::from_json(v) {
                            map.insert(k.clone(), rate);
                        }
                    }
                    source_exact.insert(src.to_lowercase(), map);
                }
            }
        }

        let mut alias = HashMap::new();
        if let Some(am) = raw.get("alias").and_then(|v| v.as_object()) {
            for (k, v) in am {
                if let Some(s) = v.as_str() {
                    alias.insert(k.clone(), s.to_string());
                }
            }
        }

        let mut fuzzy = Vec::new();
        if let Some(arr) = raw.get("fuzzy").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(needle) = item.get("match").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(ref_key) = item.get("ref").and_then(|v| v.as_str()) else {
                    continue;
                };
                let needle_l = needle.to_lowercase();
                let allows_healthcare =
                    needle_l.contains("healthcare") || ref_key.to_lowercase().contains("healthcare");
                fuzzy.push(FuzzyEntry {
                    needle: needle_l,
                    ref_key: ref_key.to_string(),
                    allows_healthcare,
                });
            }
        }

        Self {
            exact,
            exact_sorted_keys,
            source_exact,
            alias,
            fuzzy,
            price_change_times: price_change_times_set,
        }
    }
}

pub struct LitellmTable {
    pub rates: HashMap<String, PriceRate>,
    pub lower_key_map: HashMap<String, String>,
    pub bare_suffix_map: HashMap<String, Vec<(String, Option<String>)>>,
    pub sorted_entries: Vec<LitellmSortedEntry>,
}

pub struct LitellmSortedEntry {
    pub key: String,
    pub key_lower: String,
    pub key_provider: Option<String>,
    pub has_healthcare: bool,
}

fn round_ten_decimals(n: f64) -> f64 {
    (n * 1e10).round() / 1e10
}

pub fn build_litellm_table(raw: &Map<String, Value>) -> LitellmTable {
    let mut rates = HashMap::new();
    for (name, entry) in raw {
        if name.starts_with('_') {
            continue;
        }
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let mut r = PriceRate::zero();
        let mut any = false;
        if let Some(v) = obj.get("input_cost_per_token").and_then(|x| x.as_f64()) {
            r.input = round_ten_decimals(v * 1_000_000.0);
            any = true;
        }
        if let Some(v) = obj.get("output_cost_per_token").and_then(|x| x.as_f64()) {
            r.output = round_ten_decimals(v * 1_000_000.0);
            any = true;
        }
        if let Some(v) = obj
            .get("cache_read_input_token_cost")
            .and_then(|x| x.as_f64())
        {
            r.cache_read = round_ten_decimals(v * 1_000_000.0);
            any = true;
        }
        if let Some(v) = obj
            .get("cache_creation_input_token_cost")
            .and_then(|x| x.as_f64())
        {
            r.cache_write = round_ten_decimals(v * 1_000_000.0);
            any = true;
        }
        if any {
            rates.insert(name.clone(), r);
        }
    }

    let mut lower_key_map = HashMap::new();
    let mut bare_suffix_map: HashMap<String, Vec<(String, Option<String>)>> = HashMap::new();
    for key in rates.keys() {
        let kl = key.to_lowercase();
        lower_key_map.entry(kl.clone()).or_insert_with(|| key.clone());
        if let Some(pos) = kl.rfind('/') {
            if pos > 0 {
                let suffix = kl[pos..].to_string();
                bare_suffix_map
                    .entry(suffix)
                    .or_default()
                    .push((key.clone(), explicit_model_provider(key)));
            }
        }
    }

    let mut keys: Vec<String> = rates.keys().cloned().collect();
    keys.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    let sorted_entries = keys
        .into_iter()
        .map(|key| {
            let key_lower = key.to_lowercase();
            let key_provider = explicit_model_provider(&key)
                .or_else(|| canonical_model_provider(&key_lower).map(|s| s.to_string()));
            let has_healthcare = key_lower.contains("healthcare");
            LitellmSortedEntry {
                key,
                key_lower,
                key_provider,
                has_healthcare,
            }
        })
        .collect();

    LitellmTable {
        rates,
        lower_key_map,
        bare_suffix_map,
        sorted_entries,
    }
}

const SUFFIX_STRIP_PATTERNS: &[&str] = &[
    "-xhigh-fast",
    "-high-fast",
    "-medium-fast",
    "-low-fast",
    "-xhigh",
    "-high",
    "-medium",
    "-low",
    "-fast",
];

pub fn strip_reasoning_suffix(model: &str) -> String {
    for pat in SUFFIX_STRIP_PATTERNS {
        if let Some(stripped) = model.strip_suffix(pat) {
            return stripped.to_string();
        }
    }
    model.to_string()
}

fn sanitize_hyphen_lower(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_dash = true;
    for ch in s.chars() {
        let ok = ch.is_ascii_alphanumeric() || ch == '.' || (keep_slash && ch == '/');
        if ok {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn strip_parens(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        if ch == '(' {
            depth += 1;
            out.push(' ');
        } else if ch == ')' && depth > 0 {
            depth -= 1;
            out.push(' ');
        } else if depth == 0 {
            out.push(ch);
        }
    }
    out
}

pub fn normalize_antigravity_model(model: &str) -> String {
    static RE_WORDS: OnceLock<regex::Regex> = OnceLock::new();
    static RE_CLAUDE_DOT: OnceLock<regex::Regex> = OnceLock::new();
    static RE_FLASH_LITE: OnceLock<regex::Regex> = OnceLock::new();
    static RE_PRO3: OnceLock<regex::Regex> = OnceLock::new();
    static RE_OSS: OnceLock<regex::Regex> = OnceLock::new();

    let re_words = RE_WORDS
        .get_or_init(|| regex::Regex::new(r"(?i)\b(?:thinking|minimal|xhigh|high|medium|low|fast)\b").unwrap());
    let no_parens = strip_parens(model.trim());
    let no_words = re_words.replace_all(&no_parens, " ");
    let mut lower = sanitize_hyphen_lower(&no_words, false);
    lower = strip_reasoning_suffix(&lower);

    if lower.starts_with("gemini-claude-") || lower.starts_with("gemini-gpt-") {
        lower = lower[7..].to_string();
    }
    if RE_FLASH_LITE
        .get_or_init(|| regex::Regex::new(r"^gemini-3\.\d+-flash-lite").unwrap())
        .is_match(&lower)
    {
        return "gemini-2.5-flash-lite".to_string();
    }
    if RE_PRO3
        .get_or_init(|| regex::Regex::new(r"^gemini-3\.\d+-pro").unwrap())
        .is_match(&lower)
    {
        return "gemini-2.5-pro".to_string();
    }
    let re_claude_dot = RE_CLAUDE_DOT
        .get_or_init(|| regex::Regex::new(r"^claude-(sonnet|opus|haiku)-4\.(\d+)").unwrap());
    if re_claude_dot.is_match(&lower) {
        return re_claude_dot
            .replace(&lower, "claude-$1-4-$2")
            .to_string();
    }
    if RE_OSS
        .get_or_init(|| regex::Regex::new(r"^gpt-oss-120b(?:-(?:control|tiered))?$").unwrap())
        .is_match(&lower)
    {
        return "antigravity-gpt-oss-120b".to_string();
    }
    lower
}

pub fn normalize_zed_model(model: &str) -> String {
    static RE_CLAUDE_DOT: OnceLock<regex::Regex> = OnceLock::new();
    let no_parens = strip_parens(model.trim());
    let m = sanitize_hyphen_lower(&no_parens, true);
    let re = RE_CLAUDE_DOT
        .get_or_init(|| regex::Regex::new(r"^(claude-(?:sonnet|opus|haiku)-\d+)\.(\d+)").unwrap());
    re.replace(&m, "$1-$2").to_string()
}

pub fn normalize_claude_model(model: &str) -> String {
    static RE_DOT: OnceLock<regex::Regex> = OnceLock::new();
    static RE_NO_PREFIX: OnceLock<regex::Regex> = OnceLock::new();
    static RE_INVERTED: OnceLock<regex::Regex> = OnceLock::new();

    let base = model.rsplit('/').next().unwrap_or(model);
    let no_parens = strip_parens(base.trim());
    let m = sanitize_hyphen_lower(&no_parens, false);

    let re_dot = RE_DOT.get_or_init(|| {
        regex::Regex::new(r"^(claude-(?:sonnet|opus|haiku|fable|mythos)-\d+)\.(\d+)").unwrap()
    });
    if re_dot.is_match(&m) {
        return re_dot.replace(&m, "$1-$2").to_string();
    }
    let re_np = RE_NO_PREFIX
        .get_or_init(|| regex::Regex::new(r"^(sonnet|opus|haiku)-(\d+)[.-](\d+)").unwrap());
    if re_np.is_match(&m) {
        return re_np.replace(&m, "claude-$1-$2-$3").to_string();
    }
    let re_inv = RE_INVERTED.get_or_init(|| {
        regex::Regex::new(r"^claude-([4-9]|\d{2,})[.-](\d+)-(sonnet|opus|haiku)").unwrap()
    });
    if re_inv.is_match(&m) {
        return re_inv.replace(&m, "claude-$3-$1-$2").to_string();
    }
    m
}

pub fn normalize_cursor_model(model: &str) -> String {
    static RE_GEM4: OnceLock<regex::Regex> = OnceLock::new();
    static RE_HELIUM: OnceLock<regex::Regex> = OnceLock::new();
    static RE_MUSE: OnceLock<regex::Regex> = OnceLock::new();
    static RE_GROK47: OnceLock<regex::Regex> = OnceLock::new();
    static RE_GROK46: OnceLock<regex::Regex> = OnceLock::new();
    static RE_GROK45: OnceLock<regex::Regex> = OnceLock::new();

    let no_parens = strip_parens(model.trim());
    let m = sanitize_hyphen_lower(&no_parens, false);
    let parts: Vec<&str> = m.split('-').collect();
    let is_fast = parts.contains(&"fast");
    if parts.contains(&"batch") || parts.contains(&"flex") {
        return m;
    }
    if let Some(caps) = RE_GEM4
        .get_or_init(|| {
            regex::Regex::new(
                r"^gemini-4[.-](argon|carbon|hydrogen|neon)(?:-(minimal|low|medium|high|xhigh))?$",
            )
            .unwrap()
        })
        .captures(&m)
    {
        return format!("gemini-4-{}", &caps[1]);
    }
    if RE_HELIUM
        .get_or_init(|| {
            regex::Regex::new(
                r"^(?:gemini-helium|gemini-?4-?helium)(?:-(?:minimal|low|medium|high|xhigh))?$",
            )
            .unwrap()
        })
        .is_match(&m)
    {
        return "gemini-helium".to_string();
    }
    if RE_MUSE
        .get_or_init(|| {
            regex::Regex::new(
                r"^muse-wonder-1[.-]0(?:-(?:minimal|low|medium|high|xhigh|extra-high|max))?$",
            )
            .unwrap()
        })
        .is_match(&m)
    {
        return "muse-wonder-1.0".to_string();
    }
    if RE_GROK47
        .get_or_init(|| regex::Regex::new(r"^(?:cursor-)?grok-4[.-]7(?:-|$)").unwrap())
        .is_match(&m)
    {
        return if is_fast {
            "cursor-grok-4.7-fast".to_string()
        } else {
            "cursor-grok-4.7".to_string()
        };
    }
    if RE_GROK46
        .get_or_init(|| regex::Regex::new(r"^(?:cursor-)?grok-4[.-]6(?:-|$)").unwrap())
        .is_match(&m)
    {
        return if is_fast {
            "cursor-grok-4.6-fast".to_string()
        } else {
            "cursor-grok-4.6".to_string()
        };
    }
    if RE_GROK45
        .get_or_init(|| regex::Regex::new(r"^(?:cursor-)?grok-4[.-]5(?:-|$)").unwrap())
        .is_match(&m)
    {
        return if is_fast {
            "cursor-grok-4.5-fast".to_string()
        } else {
            "cursor-grok-4.5".to_string()
        };
    }

    let filtered: Vec<&str> = parts
        .into_iter()
        .filter(|p| !matches!(*p, "thinking" | "xhigh" | "high" | "medium" | "low" | "minimal"))
        .collect();
    let joined = filtered.join("-");
    if joined.starts_with("claude-") {
        return normalize_claude_model(&joined);
    }
    joined
}

fn normalize_for_source(model: &str, source: Option<&str>) -> String {
    let src = source.map(|s| s.to_lowercase()).unwrap_or_default();
    match src.as_str() {
        "acode" => {
            let t = model.trim();
            if t.eq_ignore_ascii_case("xsparkx2agent") {
                "xsparkx2".to_string()
            } else {
                t.to_string()
            }
        }
        "antigravity" => normalize_antigravity_model(model),
        "claude" | "pi-anthropic" | "prime-agent-anthropic" => normalize_claude_model(model),
        "cursor" => normalize_cursor_model(model),
        "zed" => normalize_zed_model(model),
        "unsloth" => {
            let l = model.trim().to_lowercase();
            if l.starts_with("local/") || l.starts_with("unpriced/") {
                "__tokentracker_unpriced_unsloth_model__".to_string()
            } else {
                model.to_string()
            }
        }
        "workbuddy" => {
            if model.trim().eq_ignore_ascii_case("auto") {
                "hy3-preview-agent".to_string()
            } else {
                model.to_string()
            }
        }
        _ => model.to_string(),
    }
}

fn build_dot_restored_model(model: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(\d+)-(\d+)").unwrap());
    let lower = model.to_lowercase();
    let mut cur = lower.clone();
    loop {
        let next = re.replace_all(&cur, "$1.$2").to_string();
        if next == cur {
            break;
        }
        cur = next;
    }
    if cur == lower {
        String::new()
    } else {
        cur
    }
}

fn has_delivery_tier(model: &str) -> bool {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)(?:^|[-/:_\s.(])(?:batch|flex)(?:$|[-/:_\s.)])").unwrap()
    })
    .is_match(model)
}

fn delivery_preserving_form(model: &str) -> String {
    static RE_PAREN: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE_PAREN.get_or_init(|| regex::Regex::new(r"\(([^)]*)\)").unwrap());
    let lower = model.trim().to_lowercase();
    let replaced = re.replace_all(&lower, |caps: &regex::Captures| {
        let inner = &caps[1];
        if inner.contains("batch") || inner.contains("flex") {
            format!("-{inner}-")
        } else {
            " ".to_string()
        }
    });
    sanitize_hyphen_lower(&replaced, true)
}

fn lookup_exact_ci<'a>(table: &'a HashMap<String, PriceRate>, model: &str) -> Option<&'a PriceRate> {
    if model.is_empty() {
        return None;
    }
    if let Some(v) = table.get(model) {
        return Some(v);
    }
    let lower = model.to_lowercase();
    for (k, v) in table {
        if k.to_lowercase() == lower {
            return Some(v);
        }
    }
    None
}

fn lookup_contained_exact_ci<'a>(
    exact: &'a HashMap<String, PriceRate>,
    sorted_keys: &[String],
    model: &str,
) -> Option<&'a PriceRate> {
    static RE_SKU: OnceLock<regex::Regex> = OnceLock::new();
    if model.is_empty() {
        return None;
    }
    let re_sku = RE_SKU.get_or_init(|| {
        regex::Regex::new(r"(?:^|-)(?:preview|next|exp|experimental|beta|alpha|fast|healthcare)(?:-|$)").unwrap()
    });
    let lower = model.to_lowercase();
    for key in sorted_keys {
        if key == "step-5" || key == "step-5-preview" {
            continue;
        }
        let kl = key.to_lowercase();
        if let Some(start) = lower.find(&kl) {
            let suffix = &lower[start + key.len()..];
            if suffix.starts_with('.') || suffix.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
            if re_sku.is_match(suffix) {
                continue;
            }
            if let Some(rate) = exact.get(key) {
                return Some(rate);
            }
        }
    }
    None
}

fn canonical_model_provider(model: &str) -> Option<&'static str> {
    if model.starts_with("claude-") {
        Some("anthropic")
    } else if model.starts_with("grok-") && !model.starts_with("grok-bot-") {
        Some("xai")
    } else if model.starts_with("gpt-")
        || (model.starts_with('o')
            && model.as_bytes().get(1).is_some_and(|b| b.is_ascii_digit() && *b != b'0')
            && (model.len() == 2 || model.as_bytes().get(2) == Some(&b'-')))
    {
        Some("openai")
    } else if model.starts_with("gemini-") {
        Some("google")
    } else {
        None
    }
}

fn explicit_model_provider(model: &str) -> Option<String> {
    let lower = model.to_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    if parts.len() <= 1 {
        return None;
    }
    let prefixes = &parts[..parts.len() - 1];
    let vendors = [
        "openai", "anthropic", "xai", "google", "gemini", "deepseek", "mistral", "cohere",
        "meta", "qwen", "moonshot", "xiaomi", "zai",
    ];
    let routers = ["openrouter", "litellm", "bedrock", "vertex_ai", "azure"];
    for p in prefixes.iter().rev() {
        if vendors.contains(p) {
            return Some((*p).to_string());
        }
    }
    if let Some(last) = prefixes.last() {
        if !routers.contains(last) {
            return Some((*last).to_string());
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct LookupResult {
    pub hit: bool,
    pub source: String,
    pub value: Option<PriceRate>,
}

fn miss(src: &str) -> LookupResult {
    LookupResult {
        hit: false,
        source: src.to_string(),
        value: None,
    }
}

fn hit(src: &str, rate: PriceRate) -> LookupResult {
    LookupResult {
        hit: true,
        source: src.to_string(),
        value: Some(rate),
    }
}

pub fn lookup_pricing(
    model: &str,
    curated: &CuratedTable,
    litellm: Option<&LitellmTable>,
    source: Option<&str>,
) -> LookupResult {
    if model.is_empty() {
        return miss("empty");
    }

    let raw_has_delivery = has_delivery_tier(model);
    let mut lookup_model = normalize_for_source(model, source);
    if raw_has_delivery && !has_delivery_tier(&lookup_model) {
        lookup_model = delivery_preserving_form(model);
    }
    let mut result = lookup_pricing_internal(model, &lookup_model, raw_has_delivery, curated, litellm, source);

    // #1420 Arka fallback guard: prevent curated/fuzzy fallback from pricing
    // an unverified Arka route/decoration.
    if model.to_lowercase().contains("arka") {
        let lower_norm = lookup_model.to_lowercase();
        static RE_ARKA_TOK: OnceLock<regex::Regex> = OnceLock::new();
        static RE_ROUTED_ARKA: OnceLock<regex::Regex> = OnceLock::new();
        let re_tok = RE_ARKA_TOK.get_or_init(|| regex::Regex::new(r"(?:^|[^a-z0-9])arka(?:$|[^a-z0-9])").unwrap());
        let re_routed = RE_ROUTED_ARKA.get_or_init(|| {
            regex::Regex::new(r"^(?:thinking|minimal|low|medium|high|xhigh|max|free|batch|flex)(?:$|[-_: ])").unwrap()
        });
        let raw = model.to_lowercase();
        let raw_trimmed = raw.trim();
        let is_arka_fallback_triggered = re_tok.is_match(&lower_norm)
            || raw_trimmed.starts_with("arka")
            || raw_trimmed.contains("/arka");
        if is_arka_fallback_triggered && result.source != "curated:exact"
            && result.source != "curated:arka-1.3-max"
            && result.source != "curated:arka-1.2-max"
            && result.source != "curated:cline-gateway"
            && result.source != "curated:free-suffix"
        {
            let segments: Vec<&str> = raw_trimmed
                .split('/')
                .filter(|p| p.chars().any(|c| c.is_ascii_alphanumeric()))
                .collect();
            let final_seg = strip_parens(segments.last().copied().unwrap_or("")).trim().to_string();
            let routed_arka = segments.len() > 1
                && segments[..segments.len() - 1]
                    .iter()
                    .any(|p| matches!(p.trim(), "arka" | "arka-1.1" | "arka-1-1" | "arka-1.2" | "arka-1-2" | "arka-1.2-max" | "arka-1-2-max" | "arka-1.3-max" | "arka-1-3-max"))
                && re_routed.is_match(&final_seg);
            if !final_seg.is_empty() && !re_tok.is_match(&final_seg) && !routed_arka {
                return result;
            }
            if re_tok.is_match(raw_trimmed) && raw_trimmed.contains("free") {
                return hit("curated:free-suffix", PriceRate::zero());
            }
            if routed_arka || re_tok.is_match(&final_seg) {
                result = miss("miss");
            }
        }
    }

    result
}

fn is_cline_gateway(raw_lower: &str, lower: &str) -> bool {
    static RE_CLINE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE_CLINE.get_or_init(|| regex::Regex::new(r"(?:^|[^a-z0-9])cline-(?:free|pass)[-/]").unwrap());
    raw_lower.contains("cline-free/")
        || raw_lower.contains("cline-pass/")
        || re.is_match(raw_lower)
        || re.is_match(lower)
}

fn lookup_pricing_internal(
    model: &str,
    lookup_model: &str,
    raw_has_delivery: bool,
    curated: &CuratedTable,
    litellm: Option<&LitellmTable>,
    source: Option<&str>,
) -> LookupResult {
    let lower = lookup_model.to_lowercase();
    let dot_form = build_dot_restored_model(lookup_model);
    let source_key = source.map(|s| s.to_lowercase()).unwrap_or_default();

    // 0. Source guards & source_exact
    if source_key == "workbuddy-ai" && lower.trim() == "auto" {
        return miss("miss");
    }
    if source_key == "ollama" || source_key == "mlx" {
        return hit("curated:local-runtime", PriceRate::zero());
    }
    if source_key == "cline" && lower.ends_with(":free") {
        return hit("curated:cline-free-suffix", PriceRate::zero());
    }
    if source_key == "acode" && (lower == "auto" || lower.ends_with("-auto")) {
        return miss("miss");
    }
    if source_key == "cursor" && lower.trim().starts_with("grok-bot-") {
        return miss("cursor_subscription");
    }
    if let Some(src_map) = curated.source_exact.get(&source_key) {
        if let Some(v) = lookup_exact_ci(src_map, lookup_model) {
            return hit("curated:source-exact", v.clone());
        }
    }

    let raw_lower = model.to_lowercase();
    let raw_trimmed = raw_lower.trim();
    let unpriced_by_normalizer = lookup_model == "__tokentracker_unpriced_unsloth_model__"
        || (source_key == "unsloth"
            && (raw_lower.starts_with("local/") || raw_lower.starts_with("unpriced/")));
    let any_cline = is_cline_gateway(&raw_lower, &lower);
    let delivery_sku = raw_has_delivery || has_delivery_tier(&lower) || has_delivery_tier(&raw_lower);

    // #1420 BuildItOmi Arka raw SKU matcher
    if raw_trimmed.contains("arka") {
        let arka_parts: Vec<&str> = raw_trimmed.split('/').collect();
        let last_part = arka_parts.last().copied().unwrap_or("").trim();
        let mut arka_base = last_part
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-");
        if source_key == "antigravity" && arka_base.starts_with("antigravity-arka") {
            arka_base = arka_base["antigravity-".len()..].to_string();
        }
        if arka_base == "arka"
            || arka_base.starts_with("arka-")
            || arka_base.starts_with("arka_")
            || arka_base.starts_with("arka:")
        {
            static RE_ARKA_ALIAS: OnceLock<regex::Regex> = OnceLock::new();
            let re = RE_ARKA_ALIAS.get_or_init(|| {
                regex::Regex::new(
                    r"^(arka(?:-1[.-]3-max|-1[.-]2(?:-max)?|-1[.-]1)?)(?:-(?:thinking|minimal|low|medium|high|xhigh|max))*$",
                )
                .unwrap()
            });
            let arka_name = re
                .captures(&arka_base)
                .map(|c| {
                    c[1].replace("arka-1-1", "arka-1.1")
                        .replace("arka-1-2", "arka-1.2")
                        .replace("arka-1-3", "arka-1.3")
                })
                .unwrap_or_default();
            let arka_key = match arka_name.as_str() {
                "arka" | "arka-1.3-max" => "arka-1.3-max",
                "arka-1.1" | "arka-1.2" | "arka-1.2-max" => "arka-1.2-max",
                _ => "",
            };
            let arka_free = raw_trimmed.ends_with("-free")
                || raw_trimmed.ends_with(":free")
                || any_cline
                || matches!(
                    source_key.as_str(),
                    "ollama"
                        | "mlx"
                        | "lmstudio"
                        | "pi-github-copilot"
                        | "pi-copilot"
                        | "prime-agent-github-copilot"
                        | "prime-agent-copilot"
                );
            let arka_blocked = arka_free
                || arka_parts
                    .iter()
                    .any(|p| p.trim().is_empty())
                || raw_trimmed.contains("local/")
                || raw_trimmed.contains("unpriced/")
                || raw_trimmed.contains("custom/")
                || delivery_sku;
            if !arka_blocked && !arka_key.is_empty() && !unpriced_by_normalizer {
                if let Some(rate) = curated.exact.get(arka_key) {
                    let src = if raw_trimmed == arka_key {
                        "curated:exact".to_string()
                    } else {
                        format!("curated:{arka_key}")
                    };
                    return hit(&src, rate.clone());
                }
            }
            if arka_free {
                if any_cline {
                    if let Some(gw) = curated.exact.get("cline-gateway-models") {
                        return hit("curated:cline-gateway", gw.clone());
                    }
                }
                return hit("curated:free-suffix", PriceRate::zero());
            }
            return miss("miss");
        }
    }

    // #1418 Hy4 / Hy4-agent schedule guard: only raw official aliases inherit
    // the extended discount schedule unless exact/catalog/fuzzy says otherwise.
    // Let exact matches below pick up "hy4" / "hy4-agent" directly!

    // Healthcare raw suffix validation
    {
        static RE_HC_RAW: OnceLock<regex::Regex> = OnceLock::new();
        static RE_HC_VALID: OnceLock<regex::Regex> = OnceLock::new();
        if let Some(caps) = RE_HC_RAW
            .get_or_init(|| {
                regex::Regex::new(
                    r"(?:^|[^a-z0-9])(?:gpt-6[.-]1-terra-healthcare|gpt-6-luna-healthcare)(.*)$",
                )
                .unwrap()
            })
            .captures(raw_trimmed)
        {
            let suffix = &caps[1];
            if !suffix.is_empty()
                && !RE_HC_VALID
                    .get_or_init(|| {
                        regex::Regex::new(
                            r"^(?:(?:-?(?:low|medium|high|xhigh|max)(?:-fast)?)|-fast)$",
                        )
                        .unwrap()
                    })
                    .is_match(suffix)
            {
                return miss("miss");
            }
        }
        if any_cline
            && (raw_trimmed.contains("gpt-6.1-terra-healthcare")
                || raw_trimmed.contains("gpt-6-1-terra-healthcare")
                || raw_trimmed.contains("gpt-6-luna-healthcare"))
        {
            if let Some(gw) = curated.exact.get("cline-gateway-models") {
                return hit("curated:cline-gateway", gw.clone());
            }
        }
    }

    // Step-5 / MiMo V2.6 cline gateway & exact guards
    if any_cline
        && (raw_trimmed == "step-5"
            || raw_trimmed == "step-5-preview"
            || raw_trimmed.ends_with("/step-5")
            || raw_trimmed.ends_with("/step-5-preview"))
    {
        if let Some(gw) = curated.exact.get("cline-gateway-models") {
            return hit("curated:cline-gateway", gw.clone());
        }
    }
    if any_cline
        && (raw_trimmed.ends_with("/mimo-v2.6-pro-ultraspeed")
            || raw_trimmed.ends_with("/mimo-v2.6-pro")
            || raw_trimmed.ends_with("/mimo-v2.6-flash")
            || raw_trimmed == "mimo-v2.6-pro-ultraspeed"
            || raw_trimmed == "mimo-v2.6-pro"
            || raw_trimmed == "mimo-v2.6-flash")
    {
        if let Some(gw) = curated.exact.get("cline-gateway-models") {
            return hit("curated:cline-gateway", gw.clone());
        }
    }

    // Claude Opus 5.5 fast, Fable 5.1, Opus 5.6, Sonnet 5.6
    {
        let folded = sanitize_hyphen_lower(raw_trimmed, false);
        static RE_OPUS55: OnceLock<regex::Regex> = OnceLock::new();
        static RE_FABLE51: OnceLock<regex::Regex> = OnceLock::new();
        static RE_OPUS56: OnceLock<regex::Regex> = OnceLock::new();
        static RE_SONNET56: OnceLock<regex::Regex> = OnceLock::new();
        static RE_FAST_TOK: OnceLock<regex::Regex> = OnceLock::new();
        static RE_DECOR_FAST: OnceLock<regex::Regex> = OnceLock::new();
        static RE_DECOR_NOFAST: OnceLock<regex::Regex> = OnceLock::new();

        let re_fast_tok = RE_FAST_TOK.get_or_init(|| regex::Regex::new(r"(?:^|-)fast(?:-|$)").unwrap());
        let re_decor_fast = RE_DECOR_FAST.get_or_init(|| {
            regex::Regex::new(
                r"^(?:-(?:thinking|minimal|low|medium|high|xhigh|max|fast|default|\d{8}|v\d+-\d+))*$",
            )
            .unwrap()
        });
        let re_decor_nofast = RE_DECOR_NOFAST.get_or_init(|| {
            regex::Regex::new(
                r"^(?:-(?:thinking|minimal|low|medium|high|xhigh|max|default|\d{8}|v\d+-\d+))*$",
            )
            .unwrap()
        });

        let opus55 = RE_OPUS55
            .get_or_init(|| {
                regex::Regex::new(r"(?:^|[^a-z0-9])(?:claude-)?(?:opus-5[.-]5|5[.-]5-opus)(-.*)?$")
                    .unwrap()
            })
            .captures(&folded);
        let opus55_fast = opus55
            .as_ref()
            .and_then(|c| c.get(1).map(|m| m.as_str()))
            .is_some_and(|s| re_fast_tok.is_match(s));
        if let Some(c) = &opus55 {
            let suf = c.get(1).map(|m| m.as_str()).unwrap_or("");
            if !opus55_fast && suf.contains("-fast") {
                return miss("miss");
            }
        }
        let fable51 = if opus55_fast {
            None
        } else {
            RE_FABLE51
                .get_or_init(|| {
                    regex::Regex::new(r"(?:^|[^a-z0-9])(?:claude-)?fable-5[.-]1(.*)$").unwrap()
                })
                .captures(&folded)
        };
        if opus55_fast || fable51.is_some() {
            let key = if opus55_fast {
                "claude-opus-5-5-fast"
            } else {
                "claude-fable-5-1"
            };
            let suffix = if opus55_fast {
                opus55
                    .as_ref()
                    .and_then(|c| c.get(1).map(|m| m.as_str()))
                    .unwrap_or("")
            } else {
                fable51
                    .as_ref()
                    .and_then(|c| c.get(1).map(|m| m.as_str()))
                    .unwrap_or("")
            }
            .trim_end_matches('-');
            let ok_suf = if opus55_fast {
                re_decor_fast.is_match(suffix)
            } else {
                re_decor_nofast.is_match(suffix)
            };
            let free = any_cline || raw_trimmed.ends_with("-free") || raw_trimmed.ends_with(":free");
            let blocked = unpriced_by_normalizer
                || raw_trimmed.starts_with("local/")
                || raw_trimmed.starts_with("unpriced/")
                || delivery_sku
                || free;
            if !blocked && ok_suf {
                if let Some(rate) = curated.exact.get(key) {
                    return hit(&format!("curated:{key}"), rate.clone());
                }
            }
            if free {
                if any_cline {
                    if let Some(gw) = curated.exact.get("cline-gateway-models") {
                        return hit("curated:cline-gateway", gw.clone());
                    }
                }
                return hit("curated:free-suffix", PriceRate::zero());
            }
            return miss("miss");
        }

        let opus56 = RE_OPUS56
            .get_or_init(|| {
                regex::Regex::new(
                    r"(?:^|[^a-z0-9])(?:claude-)?(?:opus-5[.-]6(?:\D|$)|5[.-]6-opus)(.*)?$",
                )
                .unwrap()
            })
            .captures(&folded);
        let sonnet56 = if opus56.is_some() {
            None
        } else {
            RE_SONNET56
                .get_or_init(|| {
                    regex::Regex::new(
                        r"(?:^|[^a-z0-9])(?:claude-)?(?:sonnet-5[.-]6(?:\D|$)|5[.-]6-sonnet)(.*)?$",
                    )
                    .unwrap()
                })
                .captures(&folded)
        };
        if opus56.is_some() || sonnet56.is_some() {
            let suffix = opus56
                .as_ref()
                .or(sonnet56.as_ref())
                .and_then(|c| c.get(1).map(|m| m.as_str()))
                .unwrap_or("")
                .trim_end_matches('-');
            let fast56 = re_fast_tok.is_match(suffix);
            let key = if opus56.is_some() {
                if fast56 {
                    "claude-opus-5-6-fast"
                } else {
                    "claude-opus-5-6"
                }
            } else {
                "claude-sonnet-5-6"
            };
            let ok_suf = if opus56.is_some() && fast56 {
                re_decor_fast.is_match(suffix)
            } else {
                re_decor_nofast.is_match(suffix)
            };
            let free = any_cline || raw_trimmed.ends_with("-free") || raw_trimmed.ends_with(":free");
            let blocked = unpriced_by_normalizer
                || raw_trimmed.starts_with("local/")
                || raw_trimmed.starts_with("unpriced/")
                || delivery_sku
                || free;
            if !blocked && ok_suf {
                if let Some(rate) = curated.exact.get(key) {
                    return hit(&format!("curated:{key}"), rate.clone());
                }
            }
            if free {
                if any_cline {
                    if let Some(gw) = curated.exact.get("cline-gateway-models") {
                        return hit("curated:cline-gateway", gw.clone());
                    }
                }
                return hit("curated:free-suffix", PriceRate::zero());
            }
            return miss("miss");
        }
    }

    // Kimi K3.2 Flash & OpenAI Cyber models
    {
        let folded = sanitize_hyphen_lower(raw_trimmed, false);
        static RE_KIMI_K32: OnceLock<regex::Regex> = OnceLock::new();
        static RE_CYBER: OnceLock<regex::Regex> = OnceLock::new();
        static RE_EFFORT: OnceLock<regex::Regex> = OnceLock::new();
        let kimi = RE_KIMI_K32
            .get_or_init(|| {
                regex::Regex::new(r"(?:^|[^a-z0-9])(?:kimi-)?k3[.-]2-flash(?:\D|$)(.*)?$").unwrap()
            })
            .captures(&folded);
        let cyber = if kimi.is_some() {
            None
        } else {
            RE_CYBER
                .get_or_init(|| {
                    regex::Regex::new(
                        r"(?:^|[^a-z0-9])(gpt-6[.-]2-cyber|gpt-6-cyber|gpt-5[.-]6-cyber)(.*)$",
                    )
                    .unwrap()
                })
                .captures(&folded)
        };
        if kimi.is_some() || cyber.is_some() {
            let key = if kimi.is_some() {
                "kimi-k3.2-flash"
            } else {
                let c = &cyber.as_ref().unwrap()[1];
                if c.starts_with("gpt-6.2") || c.starts_with("gpt-6-2") {
                    "gpt-6.2-cyber"
                } else if c == "gpt-6-cyber" {
                    "gpt-6-cyber"
                } else {
                    "gpt-5.6-cyber"
                }
            };
            let suffix = if let Some(k) = &kimi {
                k.get(1).map(|m| m.as_str()).unwrap_or("")
            } else {
                cyber.as_ref().unwrap().get(2).map(|m| m.as_str()).unwrap_or("")
            }
            .trim_end_matches('-');
            let ok_suf = RE_EFFORT
                .get_or_init(|| {
                    regex::Regex::new(r"^(?:-(?:thinking|minimal|low|medium|high|xhigh|max))*$")
                        .unwrap()
                })
                .is_match(suffix);
            let free = any_cline
                || raw_trimmed.ends_with("-free")
                || raw_trimmed.ends_with(":free")
                || lower.trim().ends_with("-free")
                || lower.trim().ends_with(":free");
            let blocked = unpriced_by_normalizer
                || raw_trimmed.starts_with("local/")
                || raw_trimmed.starts_with("unpriced/")
                || delivery_sku
                || free;
            if !blocked && ok_suf {
                if let Some(rate) = curated.exact.get(key) {
                    return hit(&format!("curated:{key}"), rate.clone());
                }
            }
            if free {
                if any_cline {
                    if let Some(gw) = curated.exact.get("cline-gateway-models") {
                        return hit("curated:cline-gateway", gw.clone());
                    }
                }
                return hit("curated:free-suffix", PriceRate::zero());
            }
            return miss("miss");
        }
    }

    // #1419 Grok 5 Beta / Grok 5 Beta 576k
    if raw_trimmed.contains("grok-5-beta") || lower.contains("grok-5-beta") {
        let mut s = raw_trimmed;
        if let Some(pos) = s.rfind('/') {
            s = &s[pos + 1..];
        }
        let s_norm = sanitize_hyphen_lower(s, false);
        let is_576k = s_norm == "grok-5-beta-576k" || s == "grok-5-beta-576k";
        let is_std = s_norm == "grok-5-beta" || s == "grok-5-beta";
        if !unpriced_by_normalizer && !any_cline && !delivery_sku && !raw_trimmed.ends_with("-free") {
            if is_576k {
                if let Some(r) = curated.exact.get("grok-5-beta-576k") {
                    return hit("curated:exact", r.clone());
                }
            }
            if is_std {
                if let Some(r) = curated.exact.get("grok-5-beta") {
                    return hit("curated:exact", r.clone());
                }
            }
        }
        if any_cline {
            if let Some(gw) = curated.exact.get("cline-gateway-models") {
                return hit("curated:cline-gateway", gw.clone());
            }
        }
        if raw_trimmed.ends_with("-free") || raw_trimmed.ends_with(":free") {
            return hit("curated:free-suffix", PriceRate::zero());
        }
    }

    // 1. CURATED exact
    if let Some(rate) = curated.exact.get(lookup_model) {
        return hit("curated:exact", rate.clone());
    }
    if let Some(rate) = lookup_exact_ci(&curated.exact, &dot_form) {
        return hit("curated:exact-dot", rate.clone());
    }

    // Qwen & Step-5 & MiMo V2.6 exact rules
    static RE_QWEN38_FLASH: OnceLock<regex::Regex> = OnceLock::new();
    static RE_QWEN38_MAX: OnceLock<regex::Regex> = OnceLock::new();
    static RE_QWEN4_MAX: OnceLock<regex::Regex> = OnceLock::new();
    if RE_QWEN38_FLASH
        .get_or_init(|| regex::Regex::new(r"(?:^|/)qwen3[.-]8-flash(?:-\d{4}-\d{2}-\d{2})?$").unwrap())
        .is_match(lower.trim())
    {
        if let Some(r) = curated.exact.get("qwen3.8-flash") {
            return hit("curated:exact", r.clone());
        }
    }
    if RE_QWEN38_MAX
        .get_or_init(|| regex::Regex::new(r"(?:^|/)qwen3[.-]8-max(?:-0902|-\d{4}-\d{2}-\d{2})?$").unwrap())
        .is_match(lower.trim())
    {
        if let Some(r) = curated.exact.get("qwen3.8-max") {
            return hit("curated:exact", r.clone());
        }
    }
    if RE_QWEN4_MAX
        .get_or_init(|| regex::Regex::new(r"(?:^|/)qwen4-max(?:-\d{4}-\d{2}-\d{2})?$").unwrap())
        .is_match(lower.trim())
    {
        if let Some(r) = curated.exact.get("qwen4-max") {
            return hit("curated:exact", r.clone());
        }
    }

    if !unpriced_by_normalizer && !any_cline && !delivery_sku && !raw_trimmed.ends_with("-free") {
        if raw_trimmed == "step-5-preview" || raw_trimmed.ends_with("/step-5-preview") {
            if let Some(r) = curated.exact.get("step-5-preview") {
                return hit("curated:exact", r.clone());
            }
        }
        if raw_trimmed == "step-5" || raw_trimmed.ends_with("/step-5") {
            if let Some(r) = curated.exact.get("step-5") {
                return hit("curated:exact", r.clone());
            }
        }
        if raw_trimmed == "mimo-v2.6-pro-ultraspeed"
            || raw_trimmed.ends_with("/mimo-v2.6-pro-ultraspeed")
        {
            if let Some(r) = curated.exact.get("mimo-v2.6-pro-ultraspeed") {
                return hit("curated:exact", r.clone());
            }
        }
        if raw_trimmed == "mimo-v2.6-pro" || raw_trimmed.ends_with("/mimo-v2.6-pro") {
            if let Some(r) = curated.exact.get("mimo-v2.6-pro") {
                return hit("curated:exact", r.clone());
            }
        }
        if raw_trimmed == "mimo-v2.6-flash" || raw_trimmed.ends_with("/mimo-v2.6-flash") {
            if let Some(r) = curated.exact.get("mimo-v2.6-flash") {
                return hit("curated:exact", r.clone());
            }
        }
    }
    if raw_trimmed.contains("mimo-v2.6") {
        return miss("miss");
    }

    // 2. LiteLLM exact
    if let Some(tbl) = litellm {
        if let Some(v) = tbl.rates.get(model) {
            return hit("litellm:exact", v.clone());
        }
        if let Some(v) = tbl.rates.get(lookup_model) {
            return hit("litellm:exact", v.clone());
        }
        let bare = lower.rsplit('/').next().unwrap_or("");
        if model.contains('/') {
            if let (Some(exp), Some(can)) = (explicit_model_provider(model), canonical_model_provider(bare)) {
                if exp == can {
                    if let Some(v) = tbl.rates.get(bare) {
                        return hit("litellm:canonical-provider", v.clone());
                    }
                }
            }
        }
        if !dot_form.is_empty() {
            let dot_key = if tbl.rates.contains_key(&dot_form) {
                Some(dot_form.clone())
            } else {
                tbl.lower_key_map.get(&dot_form).cloned()
            };
            if let Some(dk) = dot_key {
                if let Some(v) = tbl.rates.get(&dk) {
                    return hit("litellm:exact-dot", v.clone());
                }
            }
        }
    }

    if delivery_sku {
        return miss("unverified-delivery-tier");
    }
    if lower.ends_with("-free") {
        return hit(
            if source_key == "opencode" {
                "curated:opencode-free-suffix"
            } else {
                "curated:free-suffix"
            },
            PriceRate::zero(),
        );
    }

    // Gemini 4 & Gemini Helium & Gemini 3.6/3.7/3.8 Flash guards
    {
        static RE_GEM4_FAM: OnceLock<regex::Regex> = OnceLock::new();
        static RE_GEM4_SUF: OnceLock<regex::Regex> = OnceLock::new();
        let gem4_suf = RE_GEM4_SUF.get_or_init(|| {
            regex::Regex::new(
                r"^(?:-(?:control|tiered)(?:-(?:minimal|low|medium|high|xhigh))?|-(?:minimal|low|medium|high|xhigh)(?:-(?:control|tiered))?)?$",
            )
            .unwrap()
        });
        let trimmed_lower = lower.trim();
        if let Some(caps) = RE_GEM4_FAM
            .get_or_init(|| {
                regex::Regex::new(r"(?:^|[^a-z0-9])gemini-4[.-](carbon|hydrogen|neon)(.*)$").unwrap()
            })
            .captures(trimmed_lower)
        {
            let suf = &caps[2];
            if !gem4_suf.is_match(suf) {
                return miss("miss");
            }
            let fam = &caps[1];
            let key = format!("gemini-4-{fam}");
            let has_prefix = !trimmed_lower.starts_with("gemini-4");
            if (!has_prefix || fam == "neon") && curated.exact.contains_key(&key) {
                if any_cline {
                    return hit(
                        "curated:cline-gateway",
                        curated
                            .exact
                            .get("cline-gateway-models")
                            .cloned()
                            .unwrap_or_else(PriceRate::zero),
                    );
                }
                return hit(&format!("curated:{key}"), curated.exact[&key].clone());
            }
        }

        static RE_GEM_HEL: OnceLock<regex::Regex> = OnceLock::new();
        if let Some(caps) = RE_GEM_HEL
            .get_or_init(|| {
                regex::Regex::new(r"(?:^|[^a-z0-9])(?:gemini-helium|gemini-?4-?helium)(.*)$")
                    .unwrap()
            })
            .captures(trimmed_lower)
        {
            if !gem4_suf.is_match(&caps[1]) {
                return miss("miss");
            }
            if let Some(r) = curated.exact.get("gemini-helium") {
                if any_cline {
                    return hit(
                        "curated:cline-gateway",
                        curated
                            .exact
                            .get("cline-gateway-models")
                            .cloned()
                            .unwrap_or_else(PriceRate::zero),
                    );
                }
                return hit("curated:gemini-helium", r.clone());
            }
        }

        static RE_GEM3F: OnceLock<regex::Regex> = OnceLock::new();
        static RE_GEM3F_SUF: OnceLock<regex::Regex> = OnceLock::new();
        let target_dot = if dot_form.is_empty() {
            trimmed_lower
        } else {
            dot_form.trim()
        };
        if let Some(caps) = RE_GEM3F
            .get_or_init(|| {
                regex::Regex::new(r"(?:^|[^a-z0-9])(gemini-3\.[678]-flash)(.*)$").unwrap()
            })
            .captures(target_dot)
        {
            if any_cline {
                return hit(
                    "curated:cline-gateway",
                    curated
                        .exact
                        .get("cline-gateway-models")
                        .cloned()
                        .unwrap_or_else(PriceRate::zero),
                );
            }
            if !RE_GEM3F_SUF
                .get_or_init(|| {
                    regex::Regex::new(
                        r"^(?:-(?:control|tiered)(?:-(?:thinking|minimal|low|medium|high|xhigh|fast))*|(?:-(?:thinking|minimal|low|medium|high|xhigh|fast))+(?:-(?:control|tiered))?)?$",
                    )
                    .unwrap()
                })
                .is_match(&caps[2])
            {
                return miss("miss");
            }
            if let Some(r) = curated.exact.get(&caps[1]) {
                return hit(&format!("curated:{}", &caps[1]), r.clone());
            }
        }
    }

    // GPT-6.2 / GPT-6.3 strict family guards
    {
        static RE_GPT63: OnceLock<regex::Regex> = OnceLock::new();
        static RE_GPT63_SUF: OnceLock<regex::Regex> = OnceLock::new();
        static RE_GPT62: OnceLock<regex::Regex> = OnceLock::new();
        static RE_GPT62_SUF: OnceLock<regex::Regex> = OnceLock::new();
        let target_dot = if dot_form.is_empty() {
            lower.trim()
        } else {
            dot_form.trim()
        };
        if let Some(caps) = RE_GPT63
            .get_or_init(|| regex::Regex::new(r"gpt-6\.3(?:-(.*))?$").unwrap())
            .captures(target_dot)
        {
            if any_cline {
                if let Some(gw) = curated.exact.get("cline-gateway-models") {
                    return hit("curated:cline-gateway", gw.clone());
                }
            }
            let sub = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if let Some(known) = RE_GPT63_SUF
                .get_or_init(|| {
                    regex::Regex::new(
                        r"^(astra-law|astra-healthcare|astra)(?:-?(?:low|medium|high|xhigh|max)(?:-fast)?|-fast)?$",
                    )
                    .unwrap()
                })
                .captures(sub)
            {
                if let Some(v) = curated.exact.get(&format!("gpt-6.3-{}", &known[1])) {
                    return hit("curated:gpt-6.3", v.clone());
                }
            }
            return miss("miss");
        }
        if let Some(caps) = RE_GPT62
            .get_or_init(|| regex::Regex::new(r"gpt-6\.2(?:-(.*))?$").unwrap())
            .captures(target_dot)
        {
            if any_cline {
                if let Some(gw) = curated.exact.get("cline-gateway-models") {
                    return hit("curated:cline-gateway", gw.clone());
                }
            }
            let sub = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if let Some(known) = RE_GPT62_SUF
                .get_or_init(|| {
                    regex::Regex::new(
                        r"^(astra-law|astra-healthcare|sol-healthcare|astra|sol)(?:-?(?:low|medium|high|xhigh|max)(?:-fast)?|-fast)?$",
                    )
                    .unwrap()
                })
                .captures(sub)
            {
                if let Some(v) = curated.exact.get(&format!("gpt-6.2-{}", &known[1])) {
                    return hit("curated:gpt-6.2", v.clone());
                }
            }
            return miss("miss");
        }
    }

    if let Some(v) = lookup_contained_exact_ci(&curated.exact, &curated.exact_sorted_keys, &dot_form) {
        return hit("curated:exact-dot", v.clone());
    }

    // 3. CURATED alias
    if let Some(target_key) = curated.alias.get(lookup_model) {
        if let Some(v) = curated.exact.get(target_key) {
            return hit("curated:alias", v.clone());
        }
    }

    // 4. CURATED fuzzy substring
    let lower_has_hc = lower.contains("healthcare");
    let dot_has_hc = !dot_form.is_empty() && dot_form.contains("healthcare");
    for f in &curated.fuzzy {
        let Some(v) = curated.exact.get(&f.ref_key) else {
            continue;
        };
        if lower.contains(&f.needle) && (!lower_has_hc || f.allows_healthcare) {
            return hit("curated:fuzzy", v.clone());
        }
        if !dot_form.is_empty() && dot_form.contains(&f.needle) && (!dot_has_hc || f.allows_healthcare) {
            return hit("curated:fuzzy", v.clone());
        }
    }

    // 5. LiteLLM suffix-strip & prefix-strip & reverse substring
    if let Some(tbl) = litellm {
        let stripped = strip_reasoning_suffix(lookup_model);
        if stripped != lookup_model {
            if let Some(v) = tbl.rates.get(&stripped) {
                return hit("litellm:strip", v.clone());
            }
        }
        let bare = lower.rsplit('/').next().unwrap_or("");
        let input_provider = explicit_model_provider(model).or_else(|| match source_key.as_str() {
            "grok" => Some("xai".to_string()),
            "codex" => Some("openai".to_string()),
            "claude" => Some("anthropic".to_string()),
            _ => None,
        });
        let suffix = format!("/{bare}");
        if let Some(entries) = tbl.bare_suffix_map.get(&suffix) {
            let mut candidates: Vec<String> = entries
                .iter()
                .filter(|(_, ep)| {
                    input_provider
                        .as_ref()
                        .map(|ip| ep.as_ref() == Some(ip))
                        .unwrap_or(true)
                })
                .map(|(k, _)| k.clone())
                .collect();
            if !candidates.is_empty() {
                let mut sigs = HashSet::new();
                for ck in &candidates {
                    let r = &tbl.rates[ck];
                    sigs.insert(format!("{:.12}|{:.12}|{:.12}|{:.12}", r.input, r.output, r.cache_read, r.cache_write));
                }
                if sigs.len() > 1 {
                    return miss("ambiguous");
                }
                candidates.sort();
                return hit("litellm:prefix-strip", tbl.rates[&candidates[0]].clone());
            }
            if input_provider.is_some() && (!entries.is_empty() || tbl.lower_key_map.contains_key(&suffix)) {
                return miss("provider-mismatch");
            }
        }

        // 6. Reverse substring
        let input_has_hc = lower_has_hc || dot_has_hc;
        let mut best: Vec<String> = Vec::new();
        let mut best_len: Option<usize> = None;
        for e in &tbl.sorted_entries {
            if let Some(bl) = best_len {
                if e.key.len() < bl {
                    break;
                }
            }
            if let (Some(ip), Some(kp)) = (&input_provider, &e.key_provider) {
                if ip != kp {
                    continue;
                }
            }
            if input_has_hc && !e.has_healthcare {
                continue;
            }
            if lower.contains(&e.key_lower) || (!dot_form.is_empty() && dot_form.contains(&e.key_lower)) {
                best_len = Some(e.key.len());
                best.push(e.key.clone());
            }
        }
        if !best.is_empty() {
            let mut sigs = HashSet::new();
            for bk in &best {
                let r = &tbl.rates[bk];
                sigs.insert(format!("{:.12}|{:.12}|{:.12}|{:.12}", r.input, r.output, r.cache_read, r.cache_write));
            }
            if sigs.len() > 1 {
                return miss("ambiguous");
            }
            best.sort();
            return hit("litellm:fuzzy", tbl.rates[&best[0]].clone());
        }
    }

    miss("miss")
}
