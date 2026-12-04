use super::{ActionInput, InputKind, choice_options};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputValidation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Number>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub integer_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<TextFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum TextFormat {
    FileName,
    NonEmpty,
    Prefix(String),
    Suffix(String),
    Wildcard(String),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum FormatChoice {
    #[default]
    Any,
    FileName,
    NonEmpty,
    Prefix,
    Suffix,
    Wildcard,
}

impl FormatChoice {
    pub(super) const ALL: [Self; 6] = [
        Self::Any,
        Self::FileName,
        Self::NonEmpty,
        Self::Prefix,
        Self::Suffix,
        Self::Wildcard,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Any => "不限",
            Self::FileName => "合法文件名",
            Self::NonEmpty => "非空",
            Self::Prefix => "前缀",
            Self::Suffix => "后缀",
            Self::Wildcard => "通配符",
        }
    }

    pub(super) fn needs_pattern(self) -> bool {
        matches!(self, Self::Prefix | Self::Suffix | Self::Wildcard)
    }

    pub(super) fn from_format(format: Option<&TextFormat>) -> (Self, &str) {
        match format {
            None => (Self::Any, ""),
            Some(TextFormat::FileName) => (Self::FileName, ""),
            Some(TextFormat::NonEmpty) => (Self::NonEmpty, ""),
            Some(TextFormat::Prefix(text)) => (Self::Prefix, text),
            Some(TextFormat::Suffix(text)) => (Self::Suffix, text),
            Some(TextFormat::Wildcard(text)) => (Self::Wildcard, text),
        }
    }

    pub(super) fn to_format(self, pattern: String) -> Option<TextFormat> {
        Some(match self {
            Self::Any => return None,
            Self::FileName => TextFormat::FileName,
            Self::NonEmpty => TextFormat::NonEmpty,
            Self::Prefix => TextFormat::Prefix(pattern),
            Self::Suffix => TextFormat::Suffix(pattern),
            Self::Wildcard => TextFormat::Wildcard(pattern),
        })
    }
}

pub(super) fn supports_text_rules(kind: InputKind) -> bool {
    matches!(kind, InputKind::Text | InputKind::File | InputKind::Folder)
}

impl InputValidation {
    pub(super) fn check_schema(&self, kind: InputKind) -> Result<()> {
        let numeric = self.min.is_some() || self.max.is_some() || self.integer_only;
        let textual =
            self.min_length.is_some() || self.max_length.is_some() || self.format.is_some();
        if numeric && kind != InputKind::Number || textual && !supports_text_rules(kind) {
            bail!("校验规则与参数类型不匹配");
        }
        if self
            .min
            .as_ref()
            .zip(self.max.as_ref())
            .is_some_and(|(min, max)| compare_numbers(min, max).is_gt())
            || matches!((self.min_length, self.max_length), (Some(min), Some(max)) if min > max)
        {
            bail!("最小值不能大于最大值");
        }
        if matches!(&self.format, Some(TextFormat::Prefix(value) | TextFormat::Suffix(value) | TextFormat::Wildcard(value)) if value.is_empty() || value.chars().count() > 256)
        {
            bail!("格式规则需要 1 到 256 个字符");
        }
        if self
            .custom_error
            .as_ref()
            .is_some_and(|text| text.len() > 512)
        {
            bail!("自定义提示不能超过 512 字节");
        }
        Ok(())
    }

    pub(super) fn check_value(&self, value: &Value) -> Result<()> {
        let result = self.check_constraints(value);
        if result.is_err()
            && let Some(message) = self
                .custom_error
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
        {
            bail!("{message}");
        }
        result
    }

    fn check_constraints(&self, value: &Value) -> Result<()> {
        if let Some(number) = value.as_number() {
            if self.integer_only
                && number.as_i64().is_none()
                && number.as_u64().is_none()
                && number.as_f64().is_some_and(|value| value.fract() != 0.)
            {
                bail!("请输入整数");
            }
            if let Some(min) = &self.min
                && compare_numbers(number, min).is_lt()
            {
                bail!("不能小于 {min}");
            }
            if let Some(max) = &self.max
                && compare_numbers(number, max).is_gt()
            {
                bail!("不能大于 {max}");
            }
        }
        if let Some(text) = value.as_str() {
            let length = text.chars().count();
            if let Some(min) = self.min_length
                && length < min
            {
                bail!("至少输入 {min} 个字符");
            }
            if let Some(max) = self.max_length
                && length > max
            {
                bail!("最多输入 {max} 个字符");
            }
            match &self.format {
                Some(TextFormat::FileName) if !valid_file_name(text) => {
                    bail!("请输入合法的文件名，不能包含路径、保留名称或非法字符")
                }
                Some(TextFormat::NonEmpty) if text.trim().is_empty() => bail!("内容不能为空"),
                Some(TextFormat::Prefix(prefix)) if !text.starts_with(prefix) => {
                    bail!("必须以「{prefix}」开头")
                }
                Some(TextFormat::Suffix(suffix)) if !text.ends_with(suffix) => {
                    bail!("必须以「{suffix}」结尾")
                }
                Some(TextFormat::Wildcard(pattern)) if !wildcard_matches(pattern, text) => {
                    bail!("必须符合通配符「{pattern}」")
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub(super) fn compare_numbers(left: &Number, right: &Number) -> std::cmp::Ordering {
    let integer = |number: &Number| {
        number
            .as_i64()
            .map(i128::from)
            .or_else(|| number.as_u64().map(i128::from))
    };
    match (integer(left), integer(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => left
            .as_f64()
            .unwrap_or_default()
            .total_cmp(&right.as_f64().unwrap_or_default()),
    }
}

pub(super) fn valid_file_name(text: &str) -> bool {
    if text.trim().is_empty()
        || text.ends_with([' ', '.'])
        || text
            .chars()
            .any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
    {
        return false;
    }
    let stem = text
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !(matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }))
}

fn wildcard_matches(pattern: &str, text: &str) -> bool {
    let tokens = pattern.chars().collect::<Vec<_>>();
    let mut matched = vec![false; tokens.len() + 1];
    matched[0] = true;
    for (index, token) in tokens.iter().enumerate() {
        matched[index + 1] = *token == '*' && matched[index];
    }
    for character in text.chars() {
        let mut previous = matched[0];
        matched[0] = false;
        for (index, token) in tokens.iter().enumerate() {
            let current = matched[index + 1];
            matched[index + 1] = match token {
                '*' => current || matched[index],
                '?' => previous,
                literal => previous && *literal == character,
            };
            previous = current;
        }
    }
    matched[tokens.len()]
}

pub(super) fn validate_field(input: &ActionInput, value: Option<&Value>) -> Result<()> {
    let Some(value) = value else {
        if input.required {
            bail!("缺少必填参数，请填写此项");
        }
        return Ok(());
    };
    if input.required
        && (value.as_str().is_some_and(|text| text.trim().is_empty())
            || value.as_array().is_some_and(Vec::is_empty))
    {
        bail!("必填参数不能为空");
    }
    let valid = match input.kind {
        InputKind::Text | InputKind::File | InputKind::Folder | InputKind::Url => value.is_string(),
        InputKind::TrackList | InputKind::AudioFileList => value.is_array(),
        InputKind::Json => !value.is_null(),
        InputKind::Arguments => valid_arguments(value),
        InputKind::Number => value.is_number(),
        InputKind::Boolean => value.is_boolean(),
        InputKind::Choice => is_choice(input, value),
        InputKind::MultiChoice => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| is_choice(input, item))),
    };
    if !valid {
        bail!("参数类型或选项无效");
    }
    if let Some(rules) = &input.validation {
        rules.check_value(value)?;
    }
    Ok(())
}

pub(super) fn valid_arguments(value: &Value) -> bool {
    value.is_string()
        || value
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))
}

fn is_choice(input: &ActionInput, value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|choice| choice_options::has_choice_value(&input.choices, choice))
}

pub(super) fn field_value(input: &ActionInput, text: &str) -> Result<Option<Value>> {
    let value = super::configured_field_value(input, text)?;
    validate_field(input, value.as_ref())?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::{
        ActionInput, InputKind, InputValidation, TextFormat, field_value, valid_file_name,
    };
    use serde_json::json;

    fn input(kind: InputKind, validation: InputValidation) -> ActionInput {
        ActionInput {
            id: "sample".into(),
            label: "示例".into(),
            kind,
            required: true,
            advanced: false,
            validation: Some(validation),
            default_value: None,
            placeholder: None,
            choices: Vec::new(),
        }
    }

    #[test]
    fn numeric_bounds_are_inclusive_and_integer_checks_preserve_precision() {
        let field = input(
            InputKind::Number,
            InputValidation {
                min: Some(2.into()),
                max: Some(9_007_199_254_740_993_u64.into()),
                integer_only: true,
                ..Default::default()
            },
        );
        assert_eq!(field_value(&field, "2").unwrap(), Some(json!(2)));
        assert!(field_value(&field, "9007199254740993").is_ok());
        for invalid in ["1", "2.5", "9007199254740994", "NaN"] {
            assert!(field_value(&field, invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn windows_names_reject_traversal_devices_and_illegal_characters() {
        for invalid in [
            "..",
            "../song.flac",
            "相册\\song.flac",
            "C:song.flac",
            "CON.flac",
            "COM¹.mp3",
            "a?b",
            "a\0b",
            "trailing.",
            "trailing ",
        ] {
            assert!(!valid_file_name(invalid), "{invalid}");
        }
        assert!(valid_file_name("晚安 · 01.flac"));
    }

    #[test]
    fn wildcard_and_length_use_unicode_characters_and_honor_custom_message() {
        let field = input(
            InputKind::Text,
            InputValidation {
                min_length: Some(7),
                max_length: Some(12),
                format: Some(TextFormat::Wildcard("曲?*.flac".into())),
                custom_error: Some("请选择曲目文件名".into()),
                ..Default::default()
            },
        );
        assert!(field_value(&field, "曲一.flac").is_ok());
        assert!(field_value(&field, "曲一首.flac").is_ok());
        for invalid in ["曲.flac", "曲一.mp3", "曲一二三四五六七八.flac"] {
            assert_eq!(
                field_value(&field, invalid).unwrap_err().to_string(),
                "请选择曲目文件名"
            );
        }
    }

    #[test]
    fn choice_validation_accepts_alias_options_by_actual_value() {
        let mut single = input(InputKind::Choice, InputValidation::default());
        single.choices = vec!["blank_only=仅补充空白".into()];
        assert!(field_value(&single, "blank_only").is_ok());
        assert!(field_value(&single, "仅补充空白").is_err());

        let mut multiple = input(InputKind::MultiChoice, InputValidation::default());
        multiple.choices = vec!["blank_only=仅补充空白".into()];
        assert!(field_value(&multiple, "[\"blank_only\"]").is_ok());
        assert!(field_value(&multiple, "[\"仅补充空白\"]").is_err());
    }
}
