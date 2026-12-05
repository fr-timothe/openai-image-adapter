// ==============================================================
// Name:    prompt
// Goal:    Rewrite the caller's prompt before it reaches a provider:
//          replace the style line some apps hard-code, and prefix
//          edits with an instruction about the source images.
// Exports: PromptRules
// ==============================================================

/// Prompt rewrites set by the operator; both are off when empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptRules {
    /// Replaces every line that starts with `Style:`, such as the
    /// `Style: anime, ...` line of Lumiverse's Scene tool mode.
    pub style: Option<String>,
    /// Put before the prompt of a job that has source images.
    pub edit_prefix: Option<String>,
}

impl PromptRules {
    /// Returns the prompt with the rules applied. A prompt without a
    /// `Style:` line keeps its style; a job without images gets no prefix.
    pub fn apply(&self, prompt: &str, has_images: bool) -> String {
        let mut out = match &self.style {
            Some(style) => replace_style_lines(prompt, style),
            None => prompt.to_string(),
        };
        if has_images && let Some(prefix) = &self.edit_prefix {
            out = format!("{prefix}\n{out}");
        }
        out
    }
}

fn replace_style_lines(prompt: &str, style: &str) -> String {
    prompt
        .split('\n')
        .map(|line| if is_style_line(line) { style } else { line })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_style_line(line: &str) -> bool {
    line.trim_start()
        .get(..6)
        .is_some_and(|head| head.eq_ignore_ascii_case("style:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: &str =
        "A loft at night. Mood: tense.\nStyle: anime, detailed, high quality, vibrant colors.";

    fn rules(style: Option<&str>, prefix: Option<&str>) -> PromptRules {
        PromptRules {
            style: style.map(str::to_string),
            edit_prefix: prefix.map(str::to_string),
        }
    }

    #[test]
    fn no_rules_keep_the_prompt() {
        assert_eq!(PromptRules::default().apply(SCENE, true), SCENE);
    }

    #[test]
    fn the_style_line_is_replaced() {
        let out = rules(Some("Style: photorealistic photograph."), None).apply(SCENE, false);
        assert_eq!(
            out,
            "A loft at night. Mood: tense.\nStyle: photorealistic photograph."
        );
    }

    #[test]
    fn a_prompt_without_style_line_is_untouched() {
        let prompt = "Photorealistic photo of a loft. The style is moody.";
        assert_eq!(rules(Some("Style: x"), None).apply(prompt, false), prompt);
    }

    #[test]
    fn style_lines_match_any_case_and_indent() {
        let out = rules(Some("Style: real"), None).apply("a\n  STYLE: anime\r\nb", false);
        assert_eq!(out, "a\nStyle: real\nb");
    }

    #[test]
    fn the_prefix_needs_source_images() {
        let r = rules(None, Some("Keep the person of image 1."));
        assert_eq!(r.apply("a cat", false), "a cat");
        assert_eq!(r.apply("a cat", true), "Keep the person of image 1.\na cat");
    }
}
