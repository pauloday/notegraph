//! Minimal markdown parsing into styled spans for live preview.
//! Images and math are intentionally not handled yet, but the span model
//! leaves room for them.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    Heading,
    Bold,
    Italic,
    BoldItalic,
    Code,
    Link,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

/// Parse one paragraph of markdown into styled spans.
pub fn parse_paragraph(src: &str) -> Vec<Span> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(src, options);

    let mut spans: Vec<Span> = Vec::new();
    let mut stack: Vec<Style> = Vec::new();

    fn current_style(stack: &[Style]) -> Style {
        match stack.last() {
            None => Style::Plain,
            Some(Style::Bold) if stack.contains(&Style::Italic) => Style::BoldItalic,
            Some(Style::Italic) if stack.contains(&Style::Bold) => Style::BoldItalic,
            Some(s) => *s,
        }
    }

    for event in parser {
        match event {
            Event::Text(t) => {
                spans.push(Span { text: t.to_string(), style: current_style(&stack) });
            }
            Event::Code(t) => {
                spans.push(Span { text: t.to_string(), style: Style::Code });
            }
            Event::Start(tag) => match tag {
                Tag::Heading { level: _, .. } => stack.push(Style::Heading),
                Tag::Strong => stack.push(Style::Bold),
                Tag::Emphasis => stack.push(Style::Italic),
                Tag::Link { .. } => stack.push(Style::Link),
                Tag::Paragraph | Tag::Item | Tag::BlockQuote(_) => {}
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => pop_style(&mut stack, Style::Heading),
                TagEnd::Strong => pop_style(&mut stack, Style::Bold),
                TagEnd::Emphasis => pop_style(&mut stack, Style::Italic),
                TagEnd::Link => pop_style(&mut stack, Style::Link),
                _ => {}
            },
            Event::HardBreak | Event::SoftBreak => {
                spans.push(Span { text: "\n".to_string(), style: Style::Plain })
            }
            _ => {}
        }
    }
    spans
}

fn pop_style(stack: &mut Vec<Style>, style: Style) {
    if let Some(pos) = stack.iter().rposition(|s| *s == style) {
        stack.remove(pos);
    }
}

/// Strip markdown syntax to plain text (used for the raw title line).
pub fn to_plain_text(src: &str) -> String {
    parse_paragraph(src)
        .into_iter()
        .map(|s| s.text)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_and_italic() {
        let spans = parse_paragraph("a **b** _c_");
        assert_eq!(
            spans,
            vec![
                Span { text: "a ".into(), style: Style::Plain },
                Span { text: "b".into(), style: Style::Bold },
                Span { text: " ".into(), style: Style::Plain },
                Span { text: "c".into(), style: Style::Italic },
            ]
        );
    }

    #[test]
    fn heading_and_code() {
        let spans = parse_paragraph("# Title `x=1`");
        let styles: Vec<Style> = spans.iter().map(|s| s.style).collect();
        assert!(styles.contains(&Style::Heading));
        assert!(styles.contains(&Style::Code));
    }

    #[test]
    fn plain_text_strips_syntax() {
        assert_eq!(to_plain_text("**hi** there"), "hi there");
    }
}
