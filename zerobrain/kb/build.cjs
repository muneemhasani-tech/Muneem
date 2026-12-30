// Builds kb.json from the notes in this folder (zerobrain/kb/*.md). No packages, no background process.
// Run: node zerobrain/kb/build.cjs   (the tests check that kb.json matches the notes)
//
// Each note: a frontmatter block (title, keywords, as_of, links), then "## " parts. Every "## " part becomes one
// section that ZeroBrain can pick for a message. INDEX.md is the map for people and is not loaded.

const fs = require("fs");
const path = require("path");

const dir = __dirname;

function parseNote(file, md) {
  const m = md.match(/^---\n([\s\S]*?)\n---\n([\s\S]*)$/);
  if (!m) throw new Error(`${file}: no frontmatter`);
  const meta = {};
  for (const line of m[1].split("\n")) {
    const i = line.indexOf(":");
    if (i > 0) meta[line.slice(0, i).trim()] = line.slice(i + 1).trim();
  }
  const note = path.basename(file, ".md");
  const keywords = (meta.keywords || "").split(",").map((k) => k.trim().toLowerCase()).filter(Boolean);
  const sections = [];
  let cur = null;
  for (const line of m[2].split("\n")) {
    if (line.startsWith("## ")) {
      if (cur) sections.push(cur);
      cur = { note, title: meta.title || note, heading: line.slice(3).trim(), text: "" };
    } else if (cur && !line.startsWith("# ")) {
      cur.text += line + "\n";
    }
  }
  if (cur) sections.push(cur);
  return sections
    .map((s) => ({ ...s, text: s.text.trim(), keywords, as_of: meta.as_of || "" }))
    .filter((s) => s.text);
}

function build() {
  const files = fs.readdirSync(dir).filter((f) => f.endsWith(".md") && f !== "INDEX.md").sort();
  const sections = files.flatMap((f) => parseNote(f, fs.readFileSync(path.join(dir, f), "utf8")));
  const as_of = sections.map((s) => s.as_of).sort().pop() || "";
  return { version: 1, as_of, about: "Built from zerobrain/kb/*.md by build.cjs. Edit the notes, not this file.", sections };
}

module.exports = { build, parseNote };

if (require.main === module) {
  const out = JSON.stringify(build(), null, 1) + "\n";
  fs.writeFileSync(path.join(dir, "kb.json"), out);
  console.log(`kb.json: ${JSON.parse(out).sections.length} sections, ${out.length} bytes`);
}
