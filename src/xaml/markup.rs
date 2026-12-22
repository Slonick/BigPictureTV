//! Prepares the `.xaml` files for `XamlReader`, which knows neither the parts
//! from this folder (`<local:SettingsCard …>`) nor translations. A text is
//! marked with `tr:`, or with `tr(context):` where other languages need to tell
//! two uses apart.

use crate::l10n;

const NAMESPACES: [(&str, &str); 2] = [
    ("xmlns", "http://schemas.microsoft.com/winfx/2006/xaml/presentation"),
    ("xmlns:x", "http://schemas.microsoft.com/winfx/2006/xaml"),
];
/// The names of screen readers for controls that have no text of their own.
const ACCESSIBLE_NAME: &str = "AutomationProperties.Name";

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    // A value that starts with a brace would be read as a markup extension.
    if text.starts_with('{') {
        out.push_str("{}");
    }
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The context and the English text of a value that is marked for translation.
pub fn marked(value: &str) -> Option<(Option<&str>, String)> {
    let rest = value.strip_prefix("tr")?;
    let (context, english) = match rest.strip_prefix('(') {
        Some(rest) => rest.split_once("):").map(|(context, english)| (Some(context), english))?,
        None => (None, rest.strip_prefix(':')?),
    };
    Some((context, unescape(english)))
}

pub struct Tag<'a> {
    pub name: &'a str,
    pub attributes: Vec<(&'a str, String)>,
    /// `<Tag />`, without content.
    pub closed: bool,
}

impl<'a> Tag<'a> {
    /// Reads the tag at the start of the text and returns what follows it.
    pub fn read(markup: &'a str) -> Option<(Self, &'a str)> {
        let (tag, rest) = markup.strip_prefix('<')?.split_once('>')?;
        let (tag, closed) = tag.strip_suffix('/').map_or((tag, false), |tag| (tag, true));
        let (name, mut unread) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let mut attributes = Vec::new();
        while let Some((key, after)) = unread.split_once("=\"") {
            let (value, after) = after.split_once('"')?;
            attributes.push((key.trim(), value.to_string()));
            unread = after;
        }
        Some((Self { name, attributes, closed }, rest))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.attributes.iter().find(|(known, _)| *known == key).map(|(_, value)| value.as_str())
    }

    fn write(&self) -> String {
        let attributes: String = self.attributes.iter().map(|(key, value)| format!(" {key}=\"{value}\"")).collect();
        format!("<{}{attributes}{}>", self.name, if self.closed { "/" } else { "" })
    }
}

/// Replaces every opening tag. The space that only indents the file goes.
fn replace_tags<'a>(markup: &'a str, mut replace: impl FnMut(Tag<'a>) -> String) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(start) = rest.find('<') {
        out.push_str(rest[..start].trim());
        rest = &rest[start..];
        let end = rest.find('>').map_or(rest.len(), |end| end + 1);
        match Tag::read(rest).filter(|_| !rest.starts_with("</")) {
            Some((tag, _)) => out.push_str(&replace(tag)),
            None => out.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    out
}

fn without_comments(markup: &str) -> String {
    let mut pieces = markup.split("<!--");
    let mut out = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        out.push_str(piece.split_once("-->").map_or("", |(_, after)| after));
    }
    out
}

/// The attribute that `{TemplateBinding Name}` in a value stands for.
fn binding(value: &str) -> Option<(&str, String)> {
    let start = value.find("{TemplateBinding ")?;
    let (name, _) = value[start..].strip_prefix("{TemplateBinding ")?.split_once('}')?;
    Some((name, format!("{{TemplateBinding {name}}}")))
}

/// Puts the attributes and the content of a part into its template. Attributes
/// that use something the part does not have are left out, and so are elements
/// whose `x:Load` does.
fn fill(template: &str, part: &Tag, content: &str) -> String {
    let given = |name: &str| part.get(name).or_else(|| part.get(&format!("x:{name}")));
    replace_tags(template, |mut tag| {
        if tag.name == "ContentPresenter" {
            return content.to_string();
        }
        if tag.get("x:Load").and_then(binding).is_some_and(|(name, _)| given(name).is_none()) {
            return String::new();
        }
        tag.attributes.retain_mut(|(key, value)| {
            if let Some((name, placeholder)) = binding(value) {
                let Some(given) = given(name) else { return false };
                *value = value.replace(&placeholder, given);
            }
            *key != "x:Load"
        });
        tag.write()
    })
}

/// Finds the file of a part by its name.
pub type Templates = fn(&str) -> Option<&'static str>;

/// Replaces the parts by their templates.
fn expand(markup: &str, template_of: Templates) -> String {
    let mut out = String::new();
    let mut rest = markup;
    while let Some(start) = rest.find("<local:") {
        out.push_str(&rest[..start]);
        let Some((part, after)) = Tag::read(&rest[start..]) else { break };
        let (content, after) = match part.closed {
            true => ("", after),
            false => after.split_once(&format!("</{}>", part.name)).unwrap_or((after, "")),
        };
        let content = replace_tags(content, |mut tag| {
            let nameless = ["ToggleSwitch", "ComboBox"].contains(&tag.name) && tag.get(ACCESSIBLE_NAME).is_none();
            if let Some(header) = part.get("Header").filter(|_| nameless) {
                tag.attributes.push((ACCESSIBLE_NAME, header.to_string()));
            }
            tag.write()
        });
        let name = part.name.trim_start_matches("local:");
        let template = without_comments(template_of(name).unwrap_or_default());
        out.push_str(&expand(&fill(&template, &part, &content), template_of));
        rest = after;
    }
    out + rest
}

/// The markup in the current language. `values` stand in for the bindings of
/// the outermost element.
pub fn prepare(markup: &str, values: &[(&str, &str)], template_of: Templates) -> String {
    let mut outermost = true;
    replace_tags(&expand(&without_comments(markup), template_of), |mut tag| {
        tag.attributes.retain(|(key, _)| !key.starts_with("xmlns"));
        for (_, value) in &mut tag.attributes {
            if let Some((context, english)) = marked(value) {
                *value = escape(&l10n::translate(context, &english));
            } else if let Some((name, _)) = binding(value) {
                let found = values.iter().find(|(known, _)| *known == name);
                *value = found.map(|(_, text)| escape(text)).unwrap_or_default();
            }
        }
        if std::mem::take(&mut outermost) {
            let namespaces = NAMESPACES.map(|(key, value)| (key, value.to_string()));
            tag.attributes.splice(0..0, namespaces);
        }
        tag.write()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template_of(name: &str) -> Option<&'static str> {
        match name {
            "Card" => Some(
                r#"<!-- A card. --><Grid Tag="{TemplateBinding Size}">
                     <TextBlock x:Name="{TemplateBinding Name}Header" Text="{TemplateBinding Header}" />
                     <TextBlock x:Load="{TemplateBinding Description}" Text="{TemplateBinding Description}" />
                     <ContentPresenter Content="{TemplateBinding Content}" />
                   </Grid>"#,
            ),
            "Page" => Some(r#"<Panel xmlns="ignored"><local:Card Header="Inner" /></Panel>"#),
            _ => None,
        }
    }

    /// Without the outermost element, which gets the namespaces.
    fn prepared(content: &str) -> String {
        let markup = prepare(&format!("<Root>{content}</Root>"), &[("Name", "<TV>")], template_of);
        let (_, inner) = markup.split_once('>').unwrap();
        inner.strip_suffix("</Root>").unwrap().to_string()
    }

    #[test]
    fn the_outermost_element_gets_the_namespaces() {
        let markup = prepare("<!-- Note -->\n<Root\n    xmlns=\"x\"\n    A=\"1\">\n    <Child B=\"2\" />\n</Root>\n", &[], template_of);
        let namespaces = NAMESPACES.map(|(key, value)| format!(" {key}=\"{value}\"")).concat();
        assert_eq!(markup, format!("<Root{namespaces} A=\"1\"><Child B=\"2\"/></Root>"));
    }

    #[test]
    fn a_part_becomes_its_template() {
        assert_eq!(
            prepared(r#"<local:Card x:Name="Hdr" Description="Text" Header="Title"><Button A="1" /></local:Card><Next />"#),
            r#"<Grid><TextBlock x:Name="HdrHeader" Text="Title"/><TextBlock Text="Text"/><Button A="1"/></Grid><Next/>"#
        );
        assert_eq!(prepared(r#"<local:Card Size="3" Header="" />"#), r#"<Grid Tag="3"><TextBlock Text=""/></Grid>"#);
        assert_eq!(prepared("<local:Page />"), r#"<Panel><Grid><TextBlock Text="Inner"/></Grid></Panel>"#);
        assert_eq!(
            prepared(r#"<local:Card Header="" Description="" />"#),
            r#"<Grid><TextBlock Text=""/><TextBlock Text=""/></Grid>"#,
            "a text that the code fills in later stays"
        );
    }

    #[test]
    fn a_control_is_called_like_its_card() {
        assert_eq!(
            prepared(r#"<local:Card Header="HDR"><ToggleSwitch /><ComboBox AutomationProperties.Name="Own" /></local:Card>"#),
            r#"<Grid><TextBlock Text="HDR"/><ToggleSwitch AutomationProperties.Name="HDR"/><ComboBox AutomationProperties.Name="Own"/></Grid>"#
        );
    }

    #[test]
    fn texts_and_values_are_filled_in() {
        assert_eq!(prepared(r#"<T Text="tr:No &lt;such&gt; &amp; text" />"#), r#"<T Text="No &lt;such&gt; &amp; text"/>"#);
        assert_eq!(prepared(r#"<T Text="{TemplateBinding Name}" />"#), r#"<T Text="&lt;TV&gt;"/>"#);
        assert_eq!(prepared(r#"<T Text="{TemplateBinding Other}" />"#), r#"<T Text=""/>"#);
        assert_eq!(marked("tr:Audio"), Some((None, "Audio".into())));
        assert_eq!(marked("tr(page):Audio &quot;&apos;"), Some((Some("page"), "Audio \"'".into())));
        for plain in ["Audio", "true", "tr(page)", "tr Audio"] {
            assert_eq!(marked(plain), None, "{plain}");
        }
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(escape("a < b & \"c\""), "a &lt; b &amp; &quot;c&quot;");
        assert_eq!(escape("{x}"), "{}{x}");
    }
}
