//! Builds the website: `site_engine REPOSITORY OUTPUT`.
mod edit_time;
mod include;
mod links;
mod summary;
mod text;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use md_render::{MathCache, Options, Rendered, md_to_html};

use crate::{
    edit_time::EditTimes,
    summary::{Chapter, page_url},
    text::{escape, plain},
};

const SITE: &str = "https://sichanghe.github.io/";
/// The CV is published by another repository; its page here only feeds search.
const EXTERNAL_DIR: &str = "curriculum_vitae";
/// Pages mdBook generated that have no counterpart here.
const MOVED_TO_HOME: [&str; 2] = ["print.html", "toc.html"];

/// The same list at 2 addresses: a search engine that gave up on one can read the other.
const SITEMAPS: [&str; 2] = ["sitemap.xml", "sitemap_pages.xml"];

struct Page<'a> {
    chapter: &'a Chapter,
    url: String,
    edited: Option<String>,
    body: Rendered,
}

const HELP: &str = "\
Build the website.

Usage: site_engine REPOSITORY OUTPUT

  REPOSITORY  a clone of the website with its full Git history; needs git
  OUTPUT      a directory that does not exist yet

Cost: small. The whole website (about 200 pages) takes 1 to 3 s, about 1 s of
CPU and 50 MB of memory, and writes 19 MB. It starts one short git process per page,
one at a time, and reads the full Git history of each repository once.";

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if args
        .iter()
        .any(|arg| arg == Path::new("--help") || arg == Path::new("-h"))
    {
        println!("{HELP}");
        return Ok(());
    }
    let [root, out] = args.as_slice() else {
        anyhow::bail!("expected REPOSITORY and OUTPUT\n\n{HELP}")
    };
    let (src, theme) = (root.join("src"), root.join("theme"));
    ensure!(!out.exists(), "{out:?} already exists");
    let chapters = summary::parse(&read(&src.join("SUMMARY.md"))?)?;
    summary::check_unique(&chapters)?;
    let template = read(&theme.join("page.html"))?;
    let mut times = EditTimes::default();
    let mut math = MathCache::default();
    let mut footers = HashMap::new();
    for footer in fs::read_dir(theme.join("footers"))? {
        let path = footer?.path();
        footers.insert(
            path.with_extension("").file_name().map(PathBuf::from),
            read(&path)?,
        );
    }

    let mut problems = Vec::new();
    let mut pages = Vec::new();
    for chapter in &chapters {
        let Some(source) = &chapter.source else {
            continue;
        };
        let file = src.join(source);
        let (markdown, edited) = if file.is_file() {
            let markdown = include::expand(&read(&file)?, &file, &mut problems);
            (markdown, times.get(&file)?)
        } else {
            problems.push(format!(
                "SUMMARY.md lists {}, which does not exist",
                source.display()
            ));
            (format!("# {}\n", chapter.name), None)
        };
        pages.push(Page {
            chapter,
            url: page_url(source),
            edited,
            body: render(&markdown, &mut math),
        });
    }

    copy_assets(&src, out)?;
    for dir in ["css", "js", "vendor"] {
        copy_assets(&theme.join(dir), &out.join(dir))?;
    }
    fs::copy(theme.join("favicon.svg"), out.join("favicon.svg"))?;

    let robots = read(&src.join("robots.txt"))?;
    let mut written = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let section = page
            .chapter
            .source
            .as_deref()
            .and_then(|source| source.iter().next());
        let footer = footers
            .get(&section.map(PathBuf::from))
            .map_or("", String::as_str);
        let edited = page.edited.as_deref().map_or(String::new(), |time| {
            format!(
                "<p class=\"page-edit-time\">Last edited: {}</p>\n",
                time_tag(time)
            )
        });
        // The home page introduces its section itself; pages hidden from robots stay unadvertised.
        let hidden = is_hidden(&robots, &page.url);
        let section_pages = if page.url == "index.html" || hidden {
            String::new()
        } else {
            section_pages(page, &chapters)
        };
        // Large pictures further down should not slow down the first screen.
        let body = page.body.html().replace("<img ", "<img loading=\"lazy\" ");
        let about = if hidden {
            page.chapter.name.clone()
        } else {
            description(&page.chapter.name, &body)
        };
        let content = format!("{body}{section_pages}{footer}{edited}");
        let before = i.checked_sub(1).map(|i| pages[i].url.as_str());
        let after = pages.get(i + 1).map(|page| page.url.as_str());
        let html = fill(
            &template,
            &page.url,
            &page.chapter.name,
            &about,
            &content,
            before,
            after,
        );
        write(out, &page.url, &html)?;
        written.push((page.url.clone(), html));
    }

    for old in MOVED_TO_HOME {
        write(
            out,
            old,
            "<!doctype html><meta http-equiv=\"refresh\" content=\"0; url=index.html\"><a href=\"index.html\">Home</a>\n",
        )?;
    }
    // GitHub Pages serves `404.html` at any depth, so its links must be absolute.
    let body = render(&read(&src.join("404.md"))?, &mut math).html();
    let missing = fill(
        &template,
        "404.html",
        "Page not found",
        "Page not found",
        &body,
        None,
        None,
    )
    .replacen("<head>", "<head>\n        <base href=\"/\">", 1);
    write(out, "404.html", &missing)?;
    write(
        out,
        "toc.js",
        &read(&theme.join("toc.js"))?.replace("{{toc}}", &sidebar(&chapters)),
    )?;
    for name in SITEMAPS {
        write(out, name, &sitemap_xml(&pages, &robots))?;
    }
    write(out, "search.json", &search_index(&pages)?)?;

    let exists = |url: &str| Path::new(url).starts_with(EXTERNAL_DIR) || out.join(url).is_file();
    let broken: Vec<String> = links::broken(&written, exists)
        .into_iter()
        .map(|(url, link)| format!("{url} links to {link}"))
        .collect();
    warn("dead links", &broken);
    warn("mistakes in the text", &problems);
    Ok(())
}

/// GitHub shows a line of this form, with `%0A` for line breaks, on the page of the build.
fn warn(what: &str, lines: &[String]) {
    if !lines.is_empty() {
        println!(
            "::warning title={} {what}::{}",
            lines.len(),
            lines.join("%0A")
        );
    }
}

/// Text of `path` without the invisible byte order mark some editors put first.
fn read(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {path:?}"))?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn write(out: &Path, url: &str, content: &str) -> Result<()> {
    let path = out.join(url);
    fs::create_dir_all(path.parent().context("an output file has a parent")?)?;
    fs::write(&path, content).with_context(|| format!("writing {path:?}"))
}

/// Copies everything but Markdown, following symbolic links.
fn copy_assets(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from).with_context(|| format!("listing {from:?}"))? {
        let path = entry?.path();
        let target = to.join(path.file_name().context("a directory entry has a name")?);
        if path.is_dir() {
            copy_assets(&path, &target)?;
        } else if path.extension().is_none_or(|extension| extension != "md")
            && path.exists()
            && !path.ends_with(".git")
        {
            fs::copy(&path, &target).with_context(|| format!("copying {path:?}"))?;
        }
    }
    Ok(())
}

fn render(markdown: &str, math: &mut MathCache) -> Rendered {
    let link = |link: &str| {
        let html = md_to_html(link);
        match html.rsplit_once('/').unwrap_or(("", &html)) {
            (dir, name)
                if name
                    .get(.."README.html".len())
                    .is_some_and(|start| start.eq_ignore_ascii_case("README.html")) =>
            {
                let slash = if dir.is_empty() { "" } else { "/" };
                format!("{dir}{slash}index{}", &name["README".len()..])
            }
            _ => html,
        }
    };
    let options = Options {
        link: &link,
        ..Options::default()
    };
    md_render::render(markdown, &options, math)
}

fn fill(
    template: &str,
    url: &str,
    title: &str,
    description: &str,
    content: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> String {
    let root = "../".repeat(url.matches('/').count());
    let nav = |class: &str| {
        let arrow = |url: Option<&str>, rel, side, label, key, sign| {
            url.map_or(String::new(), |url| {
                format!("<a rel=\"{rel}\" href=\"{{{{root}}}}{url}\" class=\"{class} {side}\" title=\"{label} chapter\" aria-label=\"{label} chapter\" aria-keyshortcuts=\"{key}\">{sign}</a>\n")
            })
        };
        arrow(before, "prev", "previous", "Previous", "Left", "❮")
            + &arrow(after, "next prefetch", "next", "Next", "Right", "❯")
    };
    let title = escape(title);
    let title_prefix = if url == "index.html" {
        String::new()
    } else {
        format!("{title} - ")
    };
    // Content goes last so that its own braces are never treated as holes.
    template
        .replace("{{title_prefix}}", &title_prefix)
        .replace("{{title}}", &title)
        .replace("{{nav_mobile}}", &nav("mobile-nav-chapters"))
        .replace("{{nav_wide}}", &nav("nav-chapters"))
        .replace("{{root}}", &root)
        .replace("{{canonical}}", &canonical(url))
        .replacen("{{description}}", &escape(description), 1)
        .replacen("{{content}}", content, 1)
}

/// What search results and link previews show under the title:
/// the first paragraph that is long enough to be prose, otherwise the title and the start of the text.
fn description(name: &str, body: &str) -> String {
    const MIN_PROSE_CHARS: usize = 60;
    const MAX_CHARS: usize = 200;
    // Below the first subheading, prose tells about that part rather than the page.
    let body = body.split_once("</h1>").map_or(body, |(_, rest)| rest);
    let text = body
        .split("<h2")
        .next()
        .unwrap_or_default()
        .split("<p>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</p>"))
        .filter(|(paragraph, _)| !paragraph.contains("katex"))
        .map(|(paragraph, _)| plain(paragraph))
        .find(|text| text.chars().count() >= MIN_PROSE_CHARS)
        .unwrap_or_else(|| format!("{name}: {}", plain(body)));
    if text.chars().count() <= MAX_CHARS {
        return text.trim_end_matches([' ', ':']).to_string();
    }
    let start: String = text.chars().take(MAX_CHARS).collect();
    let words = start
        .rsplit_once(' ')
        .map_or(start.as_str(), |(words, _)| words);
    format!("{words}…")
}

/// Links to the pages directly below `page` in the page tree, as the section page itself may be empty.
fn section_pages(page: &Page, chapters: &[Chapter]) -> String {
    let root = "../".repeat(page.url.matches('/').count());
    let items: String = chapters
        .iter()
        .filter(|chapter| {
            chapter
                .number
                .split_last()
                .is_some_and(|(_, parent)| parent == page.chapter.number)
        })
        .filter_map(|chapter| {
            let url = chapter.url()?;
            Some(format!(
                "<li><a href=\"{root}{url}\">{}</a></li>\n",
                escape(&chapter.name)
            ))
        })
        .collect();
    if items.is_empty() {
        return items;
    }
    format!(
        "<nav class=\"section-pages\" aria-labelledby=\"section-pages-label\">\n<p id=\"section-pages-label\">In this section:</p>\n<ul>\n{items}</ul>\n</nav>\n"
    )
}

fn time_tag(time: &str) -> String {
    format!("<time datetime=\"{time}\">{}</time>", &time[..10])
}

/// Nested lists; `item` renders one chapter.
fn tree(chapters: &[Chapter], open: &str, item: impl Fn(&Chapter, bool) -> String) -> String {
    let mut html = String::new();
    let mut depth = 0;
    for (i, chapter) in chapters.iter().enumerate() {
        let level = chapter.number.len();
        if level > depth {
            html.push_str(&open.repeat(level - depth));
        } else {
            html.push_str(&"</li></ol>".repeat(depth - level));
            html.push_str("</li>");
        }
        depth = level;
        let has_children = chapters
            .get(i + 1)
            .is_some_and(|next| next.number.len() > level);
        html.push_str(&item(chapter, has_children));
    }
    html + &"</li></ol>".repeat(depth)
}

fn sidebar(chapters: &[Chapter]) -> String {
    let list = tree(
        chapters,
        "<ol class=\"section\">",
        |chapter, has_children| {
            let number: String = chapter.number.iter().map(|n| format!("{n}.")).collect();
            let expanded = if chapter.number.len() == 1 {
                " expanded"
            } else {
                ""
            };
            let label = format!(
                "<strong aria-hidden=\"true\">{number}</strong> {}",
                escape(&chapter.name)
            );
            let label = match chapter.url() {
                Some(url) => format!("<a href=\"{url}\">{label}</a>"),
                None => format!("<span>{label}</span>"),
            };
            let fold = if has_children {
                "<a class=\"chapter-fold-toggle\"><div>❱</div></a>"
            } else {
                ""
            };
            format!(
                "<li class=\"chapter-item{expanded}\"><span class=\"chapter-link-wrapper\">{label}{fold}</span>"
            )
        },
    );
    list.replacen("\"section\"", "\"chapter\"", 1)
        .replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace("${", "\\${")
}

/// Whether `robots.txt` keeps search engines away from a page.
fn is_hidden(robots: &str, url: &str) -> bool {
    robots
        .lines()
        .filter_map(|line| line.strip_prefix("Disallow: /"))
        .any(|prefix| url.starts_with(prefix.trim()))
}

/// The one address search engines should list: `a/` and `a/index.html` are the same page.
fn canonical(url: &str) -> String {
    let folder = url
        .strip_suffix("index.html")
        .filter(|folder| folder.is_empty() || folder.ends_with('/'));
    format!("{SITE}{}", links::encode(folder.unwrap_or(url)))
}

fn sitemap_xml(pages: &[Page], robots: &str) -> String {
    let mut urls: Vec<String> = pages
        .iter()
        .filter(|page| !Path::new(&page.url).starts_with(EXTERNAL_DIR))
        .filter(|page| !is_hidden(robots, &page.url))
        .map(|page| {
            let edited = page
                .edited
                .as_ref()
                .map_or(String::new(), |time| format!("<lastmod>{time}</lastmod>"));
            format!("<url><loc>{}</loc>{edited}</url>\n", canonical(&page.url))
        })
        .collect();
    urls.sort();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{}</urlset>\n",
        urls.concat()
    )
}

/// `[url, title, text]` for every heading's section, also when it has no text of its own.
fn search_index(pages: &[Page]) -> Result<String> {
    let sections: Vec<[String; 3]> = pages
        .iter()
        .flat_map(|page| search_sections(&page.url, &page.chapter.name, &page.body))
        .collect();
    Ok(serde_json::to_string(&sections)?)
}

fn search_sections(page_url: &str, page_name: &str, body: &Rendered) -> Vec<[String; 3]> {
    let html = body.html();
    let mut rest = html.as_str();
    let mut sections = Vec::new();
    let mut url = page_url.to_string();
    let mut title = page_name.to_string();
    for heading in &body.headings {
        let tag = format!("<h{} id=\"{}\"", heading.level, heading.id);
        let Some(at) = rest.find(&tag) else { continue };
        let text = plain(&rest[..at]);
        // Only the part above the first heading is worthless without text.
        if !text.is_empty() || url != page_url {
            sections.push([url, title, text]);
        }
        url = format!("{page_url}#{}", heading.id);
        let name = plain(&heading.html);
        title = if name == page_name {
            name
        } else {
            format!("{page_name} » {name}")
        };
        let end = format!("</h{}>", heading.level);
        rest = rest[at..].split_once(&end).map_or("", |(_, after)| after);
    }
    sections.push([url, title, plain(rest)]);
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_pages_have_one_address() {
        let got = ["index.html", "a/index.html", "a/my_index.html", "a/é.html"].map(canonical);
        let want = ["", "a/", "a/my_index.html", "a/%C3%A9.html"].map(|url| format!("{SITE}{url}"));
        assert_eq!(got, want);
    }

    #[test]
    fn descriptions_prefer_prose() {
        let prose = "This paragraph is long enough to tell a visitor what the page is about.";
        let html = |markdown: &str| render(markdown, &mut MathCache::default()).html();
        assert_eq!(
            description("A", &html(&format!("# A\n\nHi:\n\n{prose}\n"))),
            prose
        );
        assert_eq!(description("A", &html("# A\n\n- b\n- c\n")), "A: b c");
        assert_eq!(description("A", &html("# A\n")), "A");
        let long = description("A", &html(&"word ".repeat(99)));
        assert!(long.ends_with("word…") && long.chars().count() <= 201);
    }

    #[test]
    fn section_page_lists_only_its_direct_children() {
        let chapters = summary::parse(
            "- [N](n/index.md)\n  - [A](n/a.md)\n    - [B](n/a/b.md)\n  - [Draft]()\n- [M](m.md)\n",
        )
        .unwrap();
        let page = |i: usize| Page {
            chapter: &chapters[i],
            url: chapters[i].url().unwrap(),
            edited: None,
            body: render("", &mut MathCache::default()),
        };
        let list = section_pages(&page(0), &chapters);
        assert_eq!(list.matches("<li>").count(), 1);
        assert!(list.contains("<a href=\"../n/a.html\">A</a>"));
        assert_eq!(section_pages(&page(4), &chapters), "");
    }

    #[test]
    fn headings_without_text_can_be_searched() {
        let body = render("# A\n\n## B\n\ntext\n\n## C\n", &mut MathCache::default());
        let got: Vec<String> = search_sections("a.html", "A", &body)
            .iter()
            .map(|section| section.join("|"))
            .collect();
        assert_eq!(
            got,
            ["a.html#a|A|", "a.html#b|A » B|text", "a.html#c|A » C|"]
        );
    }
}
