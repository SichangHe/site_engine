# site_engine
(authored by agents unless marked 🧑)

Generator of [Steven's website](https://sichanghe.github.io), whose text and theme live in [their own repository](https://github.com/SichangHe/sichanghe.github.io).

- run: `site_engine REPOSITORY OUTPUT`
  - `REPOSITORY`: a clone of the website with its full Git history; needs `git`
  - `OUTPUT`: a directory that does not exist yet
- the website downloads one fixed release; a new release changes nothing there until the website asks for it

## Behavior
- `src/SUMMARY.md` lists the published pages and orders the sidebar; `foo.md` becomes `foo.html`, `README.md` becomes `index.html`
  - stops and names the line, because a page would otherwise be lost: an entry that is not a link, a page outside the nested list, a part title or separator, the same page twice
  - publishes the title alone and warns: a listed file that does not exist
- `{{#include PATH}}` inserts another file, also inside a line or an included file; `\{{#include PATH}}` shows the command itself
  - other mdBook commands and a part of a file (`PATH:1:5`) are not supported: they stay in the text, with a warning
- warns about links inside the site that lead nowhere
- warnings use the GitHub Actions format, so they appear on the GitHub page of the build; they never stop the build
- Markdown and math: `md_render` in the [`mdbook_ls` repository](https://github.com/SichangHe/mdbook_ls), pinned by commit; shared with the live preview
- edit time: last commit that touched the file, read in one pass per repository; symbolic links use the history of the repository they point into
- writes `sitemap.xml` and the same list as `sitemap_pages.xml` for search engines, `search.json` for the search box
  - pages hidden by `src/robots.txt` stay out of `sitemap.xml`
- `print.html` and `toc.html`, made by mdBook before, redirect to the home page
- the page template `theme/page.html` and the sidebar `theme/toc.js` belong to the website; the generator fills their `{{name}}` holes
  - `{{canonical}}` (since v0.2.0): the page's one address for search engines, `a/` rather than `a/index.html`; `sitemap.xml` lists the same one
  - `{{description}}`: the first paragraph of prose above the first subheading, else the title and the start of the text; the title alone for pages hidden by `src/robots.txt`
  - `{{title_prefix}}`: `Title - `, empty for the home page
- pictures load only when they come near the screen (`loading="lazy"`)
- lists the pages directly below a section page after its text, because many such pages have none; not for the home page, nor pages hidden by `src/robots.txt`

## Release
1. raise `version` in `Cargo.toml`, run `cargo check`, commit, push
2. tag that commit, e.g. `git tag v0.2.0 && git push origin v0.2.0`; GitHub tests, compiles and publishes the program with its SHA-256
3. in the website repository, change version and checksum in `scripts/build.sh`

## Past problems
- release file answers 404 for minutes after the run: somebody asked for it before the run had finished; wait for the run, then download
- a formula or price renders wrongly: fix it in `md_render` of `mdbook_ls`, with a test there, then raise `rev` in `Cargo.toml` and release
- 2 builds of the same pages differ: attribute order inside `<svg>` is random; ignore it when comparing
- a test of edit times passes here and fails on GitHub: Git versions print some time zones differently; use a zone all print alike, as the tests do
