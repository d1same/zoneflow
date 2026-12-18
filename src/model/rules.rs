use crate::model::config::AutoSnapRule;

#[derive(Debug, Clone)]
pub struct WindowIdentity {
    pub hwnd: isize,
    pub process_name: String,
    pub title: String,
}

/// Checks if a process name is listed in the exclusion list (case-insensitive).
pub fn is_excluded_process(process_name: &str, excluded: &[String]) -> bool {
    let lower = process_name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    excluded.iter().any(|ex| ex.trim().to_ascii_lowercase() == lower)
}

/// Finds the first enabled `AutoSnapRule` matching `win`.
pub fn match_rule<'a>(
    win: &WindowIdentity,
    rules: &'a [AutoSnapRule],
    require_auto_on_launch: bool,
) -> Option<&'a AutoSnapRule> {
    let proc_lower = win.process_name.trim().to_ascii_lowercase();
    let title_lower = win.title.to_ascii_lowercase();

    rules.iter().find(|rule| {
        if !rule.enabled || rule.zone_indices.is_empty() {
            return false;
        }
        if require_auto_on_launch && !rule.auto_on_launch {
            return false;
        }
        let rule_proc = rule.process_name.trim().to_ascii_lowercase();
        if !rule_proc.is_empty() && rule_proc != proc_lower {
            return false;
        }
        let rule_title = rule.title_contains.trim().to_ascii_lowercase();
        if !rule_title.is_empty() && !title_lower.contains(&rule_title) {
            return false;
        }
        !rule_proc.is_empty() || !rule_title.is_empty()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_process_and_title_case_insensitively() {
        let rules = vec![
            AutoSnapRule {
                id: "r1".into(),
                enabled: true,
                process_name: "Code.exe".into(),
                title_contains: "zones".into(),
                monitor_id: "M1".into(),
                zone_indices: vec![0],
                auto_on_launch: true,
            },
            AutoSnapRule {
                id: "r2".into(),
                enabled: true,
                process_name: "WindowsTerminal.exe".into(),
                title_contains: "".into(),
                monitor_id: "".into(),
                zone_indices: vec![2],
                auto_on_launch: false,
            },
        ];

        let code = WindowIdentity {
            hwnd: 1,
            process_name: "code.exe".into(),
            title: "main.rs - ZONES - Visual Studio Code".into(),
        };
        assert_eq!(match_rule(&code, &rules, true).map(|r| r.id.as_str()), Some("r1"));

        let term = WindowIdentity {
            hwnd: 2,
            process_name: "windowsterminal.exe".into(),
            title: "PowerShell".into(),
        };
        // auto_on_launch is false for r2
        assert!(match_rule(&term, &rules, true).is_none());
        // Manual workspace arrange matches r2
        assert_eq!(match_rule(&term, &rules, false).map(|r| r.id.as_str()), Some("r2"));
    }

    #[test]
    fn excluded_process_matches_case_insensitively() {
        let excluded = vec!["SearchHost.exe".into(), "zoneflow.exe".into()];
        assert!(is_excluded_process("searchhost.exe", &excluded));
        assert!(!is_excluded_process("notepad.exe", &excluded));
    }
}
