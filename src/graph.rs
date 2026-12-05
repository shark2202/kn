//! Standalone HTML graph export: one self-contained file, no CDN, no network.

use std::fs;
use std::path::Path;

use crate::json::J;
use crate::lint::run_lint;
use crate::vault::{find_vault_root, Vault};

const MAX_NOTE_CHARS: usize = 4000;

const TEMPLATE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>__TITLE__ — kn graph</title>
<style>
  :root { color-scheme: dark; }
  * { box-sizing: border-box; }
  body { margin: 0; height: 100vh; display: flex; font: 13px/1.5 ui-sans-serif, system-ui, sans-serif;
         background: #0b0d10; color: #d7dbe0; }
  #stage { flex: 1; position: relative; }
  canvas { display: block; width: 100%; height: 100%; cursor: grab; }
  #hud { position: absolute; left: 12px; top: 12px; display: flex; gap: 8px; align-items: center; }
  #q { width: 260px; padding: 7px 10px; border-radius: 6px; border: 1px solid #2a3038;
       background: #12161b; color: inherit; }
  #stat { padding: 4px 8px; border-radius: 6px; background: #12161b; border: 1px solid #2a3038; }
  aside { width: 420px; border-left: 1px solid #20262d; overflow: auto; padding: 16px 18px;
          background: #0e1116; }
  aside h1 { font-size: 16px; margin: 0 0 4px; }
  aside .meta { color: #8b949e; font-size: 11px; margin-bottom: 12px; }
  aside pre { white-space: pre-wrap; word-break: break-word; font: 12px/1.55 ui-monospace, monospace;
              color: #c9d1d9; }
  .tag { display: inline-block; margin: 0 4px 4px 0; padding: 1px 6px; border-radius: 4px;
         background: #1b2229; color: #9db4c0; font-size: 11px; }
</style>
</head>
<body>
<div id="stage">
  <canvas id="c"></canvas>
  <div id="hud"><input id="q" placeholder="filter nodes…" /><span id="stat"></span></div>
</div>
<aside id="pane">
  <h1>kn graph</h1>
  <div class="meta">__NODE_COUNT__ notes · __EDGE_COUNT__ links · click a node</div>
  <pre id="body"></pre>
</aside>
<script>
const DATA = __DATA__;
const canvas = document.getElementById('c');
const ctx = canvas.getContext('2d');
const pane = document.getElementById('body');
const qEl = document.getElementById('q');
const statEl = document.getElementById('stat');
let W = 0, H = 0, DPR = Math.min(window.devicePixelRatio || 1, 2);
function resize() {
  W = canvas.clientWidth; H = canvas.clientHeight;
  canvas.width = W * DPR; canvas.height = H * DPR;
  ctx.setTransform(DPR, 0, 0, DPR, 0, 0);
}
window.addEventListener('resize', resize);

const nodes = DATA.nodes.map((n, i) => Object.assign({}, n, {
  x: W / 2 + Math.cos(i) * 160, y: H / 2 + Math.sin(i) * 160, vx: 0, vy: 0
}));
const byPath = new Map(nodes.map(n => [n.id, n]));
const edges = DATA.edges.filter(e => byPath.has(e.source) && byPath.has(e.target));

const COLORS = {
  'wiki/sources': '#3fb950', 'wiki/entities': '#58a6ff', 'wiki/concepts': '#d29922',
  'wiki/patterns': '#bc8cff', 'wiki/synthesis': '#f85149', 'raw': '#8b949e', root: '#c9d1d9'
};
function colorOf(id) {
  const parts = id.split('/');
  if (parts[0] === 'wiki' && parts.length > 2) return COLORS['wiki/' + parts[1]] || '#8b949e';
  return COLORS[parts[0]] || '#8b949e';
}

let filter = '', selected = null, drag = null;
qEl.addEventListener('input', () => { filter = qEl.value.toLowerCase(); });
canvas.addEventListener('mousedown', e => {
  const n = pick(e.offsetX, e.offsetY);
  if (n) { selected = n; drag = { node: n, dx: n.x - e.offsetX, dy: n.y - e.offsetY }; show(n); }
});
canvas.addEventListener('mousemove', e => {
  if (drag) { drag.node.x = e.offsetX + drag.dx; drag.node.y = e.offsetY + drag.dy;
              drag.node.vx = drag.node.vy = 0; }
});
window.addEventListener('mouseup', () => { drag = null; });

function pick(x, y) {
  let best = null, bestD = 18;
  for (const n of nodes) {
    const d = Math.hypot(n.x - x, n.y - y);
    if (d < bestD) { bestD = d; best = n; }
  }
  return best;
}

function show(n) {
  const esc = s => s.replace(/[&<>]/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;'})[c]);
  const links = DATA.edges.filter(e => e.source === n.id || e.target === n.id);
  pane.innerHTML = '<b>' + esc(n.title) + '</b>\n' + esc(n.meta) + '\n\n' +
    '<span class="tag">' + esc(n.type || 'untyped') + '</span>\n\n' +
    esc(n.body) + (n.truncated ? '\n\n[truncated]' : '') + '\n\n— links —\n' +
    links.map(e => (e.source === n.id ? '→ ' : '← ') + esc(e.source === n.id ? e.target : e.source)).join('\n');
}

function step() {
  for (let i = 0; i < nodes.length; i++) {
    const a = nodes[i];
    for (let j = i + 1; j < nodes.length; j++) {
      const b = nodes[j];
      const dx = b.x - a.x, dy = b.y - a.y;
      const d2 = dx * dx + dy * dy || 0.01;
      if (d2 > 90000) continue;
      const f = 900 / d2;
      const d = Math.sqrt(d2);
      const fx = (dx / d) * f, fy = (dy / d) * f;
      a.vx -= fx; a.vy -= fy; b.vx += fx; b.vy += fy;
    }
  }
  for (const e of edges) {
    const a = byPath.get(e.source), b = byPath.get(e.target);
    const dx = b.x - a.x, dy = b.y - a.y;
    const d = Math.hypot(dx, dy) || 0.01;
    const f = (d - 90) * 0.004;
    a.vx += (dx / d) * f; a.vy += (dy / d) * f;
    b.vx -= (dx / d) * f; b.vy -= (dy / d) * f;
  }
  for (const n of nodes) {
    n.vx += (W / 2 - n.x) * 0.0015;
    n.vy += (H / 2 - n.y) * 0.0015;
    n.vx *= 0.85; n.vy *= 0.85;
    n.x += Math.max(-12, Math.min(12, n.vx));
    n.y += Math.max(-12, Math.min(12, n.vy));
  }
}

function draw() {
  ctx.clearRect(0, 0, W, H);
  const hot = new Set();
  if (selected) {
    hot.add(selected.id);
    for (const e of edges) {
      if (e.source === selected.id) hot.add(e.target);
      if (e.target === selected.id) hot.add(e.source);
    }
  }
  for (const e of edges) {
    const a = byPath.get(e.source), b = byPath.get(e.target);
    const lit = selected && (e.source === selected.id || e.target === selected.id);
    ctx.strokeStyle = lit ? '#58a6ff' : '#1e242b';
    ctx.lineWidth = lit ? 1.6 : 0.8;
    ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke();
  }
  for (const n of nodes) {
    const dim = (filter && !n.id.toLowerCase().includes(filter)) || (selected && !hot.has(n.id));
    ctx.globalAlpha = dim ? 0.22 : 1;
    ctx.fillStyle = colorOf(n.id);
    ctx.beginPath(); ctx.arc(n.x, n.y, n.id === (selected && selected.id) ? 7 : 4.5, 0, 7); ctx.fill();
    if (!filter || n.id.toLowerCase().includes(filter) || (selected && hot.has(n.id))) {
      ctx.fillStyle = '#8b949e';
      ctx.font = '10px ui-monospace, monospace';
      ctx.fillText(n.title.slice(0, 28), n.x + 8, n.y + 3);
    }
    ctx.globalAlpha = 1;
  }
  statEl.textContent = nodes.length + ' nodes / ' + edges.length + ' links';
}

function loop() { step(); draw(); requestAnimationFrame(loop); }
resize();
for (let i = 0; i < 300; i++) step();
loop();
</script>
</body>
</html>
"#;

#[derive(Clone, Debug)]
pub struct ExportReport {
    pub out: String,
    pub nodes: usize,
    pub edges: usize,
    pub bytes: usize,
}

pub fn build_payload(vault_path: &Path) -> std::io::Result<(String, J, J, usize, usize)> {
    let root = find_vault_root(vault_path);
    let vault = Vault::load(&root)?;
    let report = run_lint(&root, false)?;
    let (inbound, _broken) = vault.build_graph();

    let mut nodes: Vec<J> = Vec::new();
    for rel in vault.notes.keys() {
        let note = &vault.notes[rel];
        let yaml = &note.doc.yaml;
        let title = yaml
            .get("title")
            .and_then(crate::yaml::Yaml::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&note.base_name)
            .to_string();
        let concept_type = yaml
            .get("type")
            .and_then(crate::yaml::Yaml::as_str)
            .unwrap_or("")
            .to_string();
        let status = yaml
            .get("status")
            .and_then(crate::yaml::Yaml::as_str)
            .unwrap_or("stable")
            .to_string();
        let body = if note.doc.has_frontmatter {
            note.doc.body.clone()
        } else {
            note.text.clone()
        };
        let body = body.trim().to_string();
        let truncated = body.chars().count() > MAX_NOTE_CHARS;
        let body: String = body.chars().take(MAX_NOTE_CHARS).collect();
        nodes.push(J::obj(vec![
            ("id", J::s(rel.clone())),
            ("title", J::s(title)),
            ("type", J::s(concept_type)),
            (
                "meta",
                J::s(format!(
                    "{rel} · status: {status} · trust: {}",
                    crate::spec::derive_trust_tier(yaml)
                )),
            ),
            ("body", J::s(body)),
            ("truncated", J::Bool(truncated)),
            (
                "inbound",
                J::UInt(inbound.get(rel).map(|set| set.len()).unwrap_or(0)),
            ),
        ]));
    }

    let mut edges: Vec<J> = Vec::new();
    for (dst, sources) in &inbound {
        for src in sources {
            edges.push(J::obj(vec![
                ("source", J::s(src.clone())),
                ("target", J::s(dst.clone())),
            ]));
        }
    }
    let _ = report;
    let node_count = nodes.len();
    let edge_count = edges.len();
    Ok((
        root.to_string_lossy().into_owned(),
        J::Arr(nodes),
        J::Arr(edges),
        node_count,
        edge_count,
    ))
}

pub fn export_html(vault_path: &Path, out_path: &Path) -> std::io::Result<ExportReport> {
    let (root, nodes, edges, node_count, edge_count) = build_payload(vault_path)?;
    let data = J::obj(vec![("nodes", nodes), ("edges", edges)])
        .compact()
        .replace("</", "<\\/");
    let title = Path::new(&root)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "vault".to_string());
    let html = TEMPLATE
        .replace("__TITLE__", &title)
        .replace("__NODE_COUNT__", &node_count.to_string())
        .replace("__EDGE_COUNT__", &edge_count.to_string())
        .replace("__DATA__", &data);
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(out_path, &html)?;
    Ok(ExportReport {
        out: out_path.to_string_lossy().into_owned(),
        nodes: node_count,
        edges: edge_count,
        bytes: html.len(),
    })
}
