/**
 * Reduces a Markdown message body to one readable line.
 *
 * The previews (pinned bar, pinned list) do not try to render the Markdown,
 * only to remove its markup so that the preview can be read.
 */
export function plainPreview(raw: string): string {
  return raw
    // Code blocks: keep the content, drop the fences and the language.
    .replace(/```[a-zA-Z0-9-]*\n?/g, " ")
    .replace(/`([^`]*)`/g, "$1")
    // Pictures before links: `![alt](url)` must not leave an orphan `!`.
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    // Headings, quotes and bullets at the start of a line.
    .replace(/^\s{0,3}#{1,6}\s+/gm, "")
    .replace(/^\s{0,3}>\s?/gm, "")
    .replace(/^\s{0,3}[-*+]\s+/gm, "")
    // Emphasis: remove the markers, not the text.
    .replace(/(\*\*|__)(.*?)\1/g, "$2")
    .replace(/(\*|_)(.*?)\1/g, "$2")
    .replace(/~~(.*?)~~/g, "$1")
    // Every preview fits on one line.
    .replace(/\s+/g, " ")
    .trim();
}
