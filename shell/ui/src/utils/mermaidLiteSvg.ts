// Deterministic zero-dependency Mermaid flowchart/graph -> safe SVG renderer.
// No external CDN, no inline scripts. Supports common TD/TB/LR node/edge syntax
// and gracefully renders a readable fallback card for unsupported diagram types.

function escapeXml(raw: string): string {
    return raw
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#39;');
}

interface ParsedNode {
    id: string;
    label: string;
}

interface ParsedEdge {
    from: string;
    to: string;
}

function cleanNodeToken(raw: string): ParsedNode | null {
    const t = raw.trim();
    if (!t) return null;
    const match = /^([A-Za-z0-9_-]+)\s*(?:\["?([^"\]]+)"?\]|\("?([^")]+)"?\)|\{"?([^"}]+)"?\})?$/.exec(t);
    if (!match) return null;
    const id = match[1];
    const label = (match[2] || match[3] || match[4] || id).trim();
    return { id, label };
}

export function renderMermaidLiteToSvg(source: string): string {
    const lines = source
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter((l) => l.length > 0 && !l.startsWith('%%'));

    const header = lines[0] ?? '';
    const isFlow = /^(?:flowchart|graph)\s+(TD|TB|LR|RL)\b/i.exec(header);
    if (!isFlow) {
        const escapedLines = lines
            .slice(0, 24)
            .map(
                (l, i) =>
                    `<text x="20" y="${54 + i * 18}" fill="#cbd5e1" font-family="monospace" font-size="12">${escapeXml(l.slice(0, 90))}</text>`,
            )
            .join('');
        const h = Math.max(140, 80 + Math.min(lines.length, 24) * 18);
        return `<svg xmlns="http://www.w3.org/2000/svg" width="680" height="${h}" viewBox="0 0 680 ${h}">
  <rect width="100%" height="100%" rx="12" fill="#0f172a"/>
  <text x="20" y="28" fill="#22d3ee" font-family="monospace" font-size="13" font-weight="bold">Diagram Source (preview)</text>
  ${escapedLines}
</svg>`;
    }

    const direction = isFlow[1].toUpperCase();
    const isHorizontal = direction === 'LR' || direction === 'RL';
    const nodeMap = new Map<string, ParsedNode>();
    const edges: ParsedEdge[] = [];

    for (const line of lines.slice(1)) {
        const arrowSplit = line.split(/\s*(?:-->|==>|-.->|---)\s*/);
        if (arrowSplit.length >= 2) {
            for (let i = 0; i < arrowSplit.length - 1; i += 1) {
                const left = cleanNodeToken(arrowSplit[i].replace(/\|[^|]*\|/g, ''));
                const right = cleanNodeToken(arrowSplit[i + 1].replace(/\|[^|]*\|/g, ''));
                if (left && right) {
                    if (!nodeMap.has(left.id)) nodeMap.set(left.id, left);
                    if (!nodeMap.has(right.id)) nodeMap.set(right.id, right);
                    edges.push({ from: left.id, to: right.id });
                }
            }
        } else {
            const solo = cleanNodeToken(line);
            if (solo && !nodeMap.has(solo.id)) nodeMap.set(solo.id, solo);
        }
    }

    const nodes = Array.from(nodeMap.values());
    if (nodes.length === 0) {
        return `<svg xmlns="http://www.w3.org/2000/svg" width="480" height="120" viewBox="0 0 480 120">
  <rect width="100%" height="100%" rx="12" fill="#0f172a"/>
  <text x="240" y="64" text-anchor="middle" fill="#94a3b8" font-family="monospace" font-size="13">No nodes parsed</text>
</svg>`;
    }

    const boxW = 160;
    const boxH = 48;
    const gap = 46;
    const pad = 32;
    const positions = new Map<string, { x: number; y: number }>();
    nodes.forEach((n, idx) => {
        if (isHorizontal) {
            positions.set(n.id, { x: pad + idx * (boxW + gap), y: pad + 32 });
        } else {
            positions.set(n.id, { x: pad + 40, y: pad + idx * (boxH + gap) });
        }
    });

    const width = isHorizontal ? pad * 2 + nodes.length * boxW + (nodes.length - 1) * gap : 360;
    const height = isHorizontal ? pad * 2 + boxH + 64 : pad * 2 + nodes.length * boxH + (nodes.length - 1) * gap;

    const edgeSvg = edges
        .map((e) => {
            const a = positions.get(e.from);
            const b = positions.get(e.to);
            if (!a || !b) return '';
            const x1 = isHorizontal ? a.x + boxW : a.x + boxW / 2;
            const y1 = isHorizontal ? a.y + boxH / 2 : a.y + boxH;
            const x2 = isHorizontal ? b.x : b.x + boxW / 2;
            const y2 = isHorizontal ? b.y + boxH / 2 : b.y;
            return `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#22d3ee" stroke-width="2" marker-end="url(#arrow)"/>`;
        })
        .join('\n  ');

    const nodeSvg = nodes
        .map((n) => {
            const p = positions.get(n.id)!;
            const shortLabel = n.label.length > 22 ? `${n.label.slice(0, 21)}…` : n.label;
            return `<g>
    <rect x="${p.x}" y="${p.y}" width="${boxW}" height="${boxH}" rx="10" fill="#1e293b" stroke="#38bdf8" stroke-width="1.5"/>
    <text x="${p.x + boxW / 2}" y="${p.y + boxH / 2 + 4}" text-anchor="middle" fill="#f1f5f9" font-family="system-ui, sans-serif" font-size="12">${escapeXml(shortLabel)}</text>
  </g>`;
        })
        .join('\n  ');

    return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
  <defs>
    <marker id="arrow" markerWidth="10" markerHeight="10" refX="8" refY="3" orient="auto">
      <path d="M0,0 L0,6 L9,3 z" fill="#22d3ee"/>
    </marker>
  </defs>
  <rect width="100%" height="100%" rx="12" fill="#0f172a"/>
  ${edgeSvg}
  ${nodeSvg}
</svg>`;
}
