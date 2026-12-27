// Writes THIRD-PARTY-NOTICES.txt for everything shipped inside the launcher binaries.
// Usage: node scripts/generate-third-party-notices.mjs <output file>
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const out = process.argv[2] ?? path.join(root, "THIRD-PARTY-NOTICES.txt");
const isLicense = (name) => /^(licen[cs]e|copying|notice)/i.test(name);

/** @type {{name: string, version: string, license: string, dir: string}[]} */
const packages = [];

const seen = new Set();
function addNpm(name, from) {
  let dir = from;
  while (!fs.existsSync(path.join(dir, "node_modules", name, "package.json"))) {
    const parent = path.dirname(dir);
    if (parent === dir) return;
    dir = parent;
  }
  const pkgDir = path.join(dir, "node_modules", name);
  if (seen.has(pkgDir)) return;
  seen.add(pkgDir);
  const pkg = JSON.parse(fs.readFileSync(path.join(pkgDir, "package.json"), "utf8"));
  packages.push({ name, version: pkg.version, license: String(pkg.license ?? "see text"), dir: pkgDir });
  for (const dep of Object.keys(pkg.dependencies ?? {})) addNpm(dep, pkgDir);
}
const rootPkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
for (const dep of Object.keys(rootPkg.dependencies)) {
  // Build-time Tailwind plugin, not part of the bundle.
  if (dep !== "tailwindcss-animate") addNpm(dep, root);
}

const meta = JSON.parse(
  execFileSync(
    "cargo",
    ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
    { cwd: root, maxBuffer: 1 << 28, encoding: "utf8" }
  )
);
const nodes = new Map(meta.resolve.nodes.map((node) => [node.id, node]));
const byId = new Map(meta.packages.map((pkg) => [pkg.id, pkg]));
const members = new Set(meta.workspace_members);
const linked = new Set();
const queue = meta.packages
  .filter((pkg) => members.has(pkg.id) && pkg.name !== "lh-signer")
  .map((pkg) => pkg.id);
while (queue.length > 0) {
  const id = queue.pop();
  if (linked.has(id)) continue;
  linked.add(id);
  for (const dep of nodes.get(id).deps) {
    if (dep.dep_kinds.some((kind) => kind.kind === null)) queue.push(dep.pkg);
  }
}
for (const id of linked) {
  if (members.has(id)) continue;
  const pkg = byId.get(id);
  packages.push({
    name: pkg.name,
    version: pkg.version,
    license: pkg.license ?? "see text",
    dir: path.dirname(pkg.manifest_path),
  });
}
packages.sort((a, b) => a.name.localeCompare(b.name));

/** License text -> packages that use it. */
const texts = new Map();
for (const pkg of packages) {
  const files = fs
    .readdirSync(pkg.dir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && isLicense(entry.name));
  for (const file of files) {
    const text = fs.readFileSync(path.join(pkg.dir, file.name), "utf8").replace(/\r\n/g, "\n").trim();
    if (!texts.has(text)) texts.set(text, []);
    texts.get(text).push(`${pkg.name} ${pkg.version}`);
  }
}

const line = "=".repeat(78);
const reactBits = fs.readFileSync(path.join(root, "src/components/reactbits/LICENSE.md"), "utf8").trim();
const body = [
  "THIRD-PARTY NOTICES - Aiorila-LHLauncher",
  "",
  "This software includes the third-party components listed below.",
  "",
  line,
  "React Bits (ClickSpark, GlareHover, Magnet, SpotlightCard; modified)",
  "https://reactbits.dev",
  line,
  reactBits,
  "",
  line,
  "Components and licenses",
  line,
  ...packages.map((pkg) => `${pkg.name} ${pkg.version} - ${pkg.license}`),
  "",
  ...[...texts].flatMap(([text, users]) => [line, users.join(", "), line, text, ""]),
].join("\n");
fs.writeFileSync(out, body.replace(/\n/g, "\r\n"));
console.log(`${out}: ${packages.length} components, ${texts.size} license texts, ${body.length} bytes`);
