#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChoiceOption {
    pub(crate) value: String,
    pub(crate) label: String,
}

pub(crate) fn choice_value(raw: &str) -> &str {
    let raw = raw.trim();
    raw.split_once('=')
        .map(|(value, _)| value.trim())
        .filter(|value| !value.is_empty())
        .unwrap_or(raw)
}

pub(crate) fn builtin_choice_alias(value: &str) -> Option<&'static str> {
    Some(match value {
        "blank_only" => "仅补充空白",
        "overwrite_all" => "覆盖全部",
        "skip" => "跳过",
        "overwrite" => "覆盖",
        "rename" | "rename_existing" => "自动重命名",
        "keep_both" => "保留两者",
        "fail" => "报错停止",
        "flac" => "FLAC 无损",
        "flac24bit" | "hires" => "Hi-Res 无损",
        "320k" => "320k 高品质",
        "exhigh" => "极高音质",
        "128k" => "128k 标准",
        "standard" => "标准音质",
        "lossless" => "无损",
        "jymaster" => "臻品母带 (Master)",
        "jyeffect" => "高清环绕声",
        "sky" => "沉浸环绕声",
        "inherit" => "跟随下载设置",
        "by_playlist" => "按歌单名建子目录",
        "by_artist" => "按歌手分目录",
        "by_artist_album" => "按歌手/专辑分目录",
        "flat" => "平铺到保存目录",
        "tags_only" => "仅标签信息",
        "lyrics_only" => "仅歌词",
        "cover_only" => "仅封面",
        "shutdown" => "关机",
        "restart" | "reboot" => "重启",
        "sleep" => "睡眠",
        "hibernate" => "休眠",
        "lock" => "锁屏",
        "logoff" => "注销",
        "tags" => "标签",
        "lyrics" => "歌词",
        "cover" => "封面",
        "title" => "标题",
        "artist" => "歌手",
        "album" => "专辑",
        "all" => "全部",
        "any" => "任一",
        "auto" => "自动",
        "none" => "无",
        "netease" => "网易云音乐",
        "qq" => "QQ 音乐",
        "kugou" => "酷狗音乐",
        "kuwo" => "酷我音乐",
        "migu" => "咪咕音乐",
        "apple" => "Apple Music",
        "musicbrainz" => "MusicBrainz",
        "lrclib" => "LRCLIB",
        "amll" => "AMLL",
        "chksz" => "ChKSz",
        _ => return None,
    })
}

pub(crate) fn parse_choice_option(raw: &str) -> ChoiceOption {
    if let Some((value, label)) = raw.trim().split_once('=') {
        let value = value.trim();
        let label = label.trim();
        if !value.is_empty() && !label.is_empty() {
            return ChoiceOption {
                value: value.to_owned(),
                label: label.to_owned(),
            };
        }
    }

    let value = choice_value(raw).to_owned();
    let label = builtin_choice_alias(&value)
        .map(str::to_owned)
        .unwrap_or_else(|| value.clone());
    ChoiceOption { value, label }
}

pub(crate) fn parse_choice_options(choices: &[String]) -> Vec<ChoiceOption> {
    choices
        .iter()
        .filter(|choice| !choice.trim().is_empty())
        .map(|choice| parse_choice_option(choice))
        .collect()
}

pub(crate) fn display_label_for_value(choices: &[String], actual_value: &str) -> String {
    choices
        .iter()
        .find(|choice| choice_value(choice) == actual_value)
        .map(|choice| parse_choice_option(choice).label)
        .or_else(|| builtin_choice_alias(actual_value).map(str::to_owned))
        .unwrap_or_else(|| actual_value.to_owned())
}

pub(crate) fn has_choice_value(choices: &[String], actual_value: &str) -> bool {
    choices
        .iter()
        .any(|choice| choice_value(choice) == actual_value)
}

#[cfg(test)]
mod tests {
    use super::{
        ChoiceOption, builtin_choice_alias, choice_value, display_label_for_value,
        has_choice_value, parse_choice_option, parse_choice_options,
    };

    #[test]
    fn parses_explicit_alias_and_builtin_alias() {
        assert_eq!(
            parse_choice_option(" blank_only = 仅补充空白 "),
            ChoiceOption {
                value: "blank_only".into(),
                label: "仅补充空白".into(),
            }
        );
        assert_eq!(parse_choice_option("blank_only").label, "仅补充空白");
        assert_eq!(builtin_choice_alias("blank_only"), Some("仅补充空白"));
    }

    #[test]
    fn preserves_plain_values_and_skips_empty_options() {
        assert_eq!(parse_choice_option("A").value, "A");
        assert_eq!(parse_choice_option("A").label, "A");
        assert_eq!(choice_value(" A "), "A");
        assert_eq!(choice_value(" =label "), "=label");
        assert_eq!(choice_value(" value = "), "value");
        assert_eq!(choice_value(" = "), "=");
        assert_eq!(
            parse_choice_options(&[" ".into(), "\t".into(), "A".into()]),
            vec![ChoiceOption {
                value: "A".into(),
                label: "A".into(),
            }]
        );
    }

    #[test]
    fn looks_up_display_labels_and_actual_values() {
        let choices = vec![
            "blank_only=仅补充空白".into(),
            "overwrite_all=覆盖全部".into(),
            "A".into(),
        ];
        assert_eq!(
            display_label_for_value(&choices, "blank_only"),
            "仅补充空白"
        );
        assert_eq!(
            display_label_for_value(&choices, "overwrite_all"),
            "覆盖全部"
        );
        assert_eq!(display_label_for_value(&choices, "A"), "A");
        assert_eq!(display_label_for_value(&[], "blank_only"), "仅补充空白");
        assert_eq!(display_label_for_value(&[], "custom"), "custom");
        assert!(has_choice_value(&choices, "blank_only"));
        assert!(has_choice_value(&choices, "A"));
        assert!(!has_choice_value(&choices, "仅补充空白"));
    }
}
