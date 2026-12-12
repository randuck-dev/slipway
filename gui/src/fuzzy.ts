// Fuzzy-ish matching for the palette: every word of the query must match, in any order. A word matches as a
// substring (best) or as a subsequence (looser). The score ranks matches; null means no match.

const isWordStart = (t: string, i: number) => i === 0 || !/[a-z0-9]/.test(t[i - 1]!);

function wordScore(w: string, t: string): number | null {
  const at = t.indexOf(w);
  if (at >= 0) return 100 + (isWordStart(t, at) ? 30 : 0) - Math.min(at, 40) * 0.2;
  // subsequence: greedy, penalise the gaps
  let pos = -1, gaps = 0, starts = 0;
  for (const ch of w) {
    const nx = t.indexOf(ch, pos + 1);
    if (nx < 0) return null;
    if (pos >= 0) gaps += nx - pos - 1;
    if (isWordStart(t, nx)) starts++;
    pos = nx;
  }
  return Math.max(1, 40 + starts * 4 - gaps * 0.6);
}

export function fuzzyScore(query: string, text: string): number | null {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return 0;
  const t = text.toLowerCase();
  let total = 0;
  for (const w of words) {
    const s = wordScore(w, t);
    if (s === null) return null;
    total += s;
  }
  return total;
}
