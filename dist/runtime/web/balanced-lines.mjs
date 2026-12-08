const CJK_RE = /[\u3000-\u303f\u3040-\u309f\u30a0-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7af\uff00-\uffef]/;

function tokenize(text) {
    const out = [];
    let buf = '';
    let pendingSpace = false;  // 记下「上一个字符是空白」，下一个实义字符需要前置一个空格
    const flush = () => {
        if (buf) {
            out.push({
                text: buf,
                weight: buf.length * 0.5,
                leadingSpace: pendingSpace && out.length > 0,
            });
            buf = '';
            pendingSpace = false;
        }
    };
    for (const ch of text) {
        if (/\s/.test(ch)) {
            flush();
            pendingSpace = true;
        } else if (CJK_RE.test(ch)) {
            flush();
            out.push({ text: ch, weight: 1, leadingSpace: pendingSpace && out.length > 0 });
            pendingSpace = false;
        } else {
            buf += ch;
        }
    }
    flush();
    return out;
}

function joinTokens(tokens) {
    let s = '';
    for (let i = 0; i < tokens.length; i++) {
        const t = tokens[i];
        if (i > 0 && t.leadingSpace) s += ' ';
        s += t.text;
    }
    return s;
}

/**
 * 贪心均分 tokens 到 N 行。保证每行都有 token，且每行权重接近 total/N。
 * @returns {Array<Array<Object>>}  每行 token 数组
 */
function splitLinesTokens(tokens, N) {
    if (!tokens.length) return [];
    if (N <= 1 || tokens.length <= 1) return [tokens.slice()];
    if (tokens.length <= N) return tokens.map(t => [t]);

    const total = tokens.reduce((s, t) => s + t.weight, 0);
    const target = total / N;
    const lines = [];
    let cur = [], curW = 0;

    for (let i = 0; i < tokens.length; i++) {
        const t = tokens[i];
        const linesLeftAfterCur = N - lines.length - 1;
        const tokensLeftIncludingCur = tokens.length - i;
        if (tokensLeftIncludingCur <= linesLeftAfterCur && cur.length > 0) {
            lines.push(cur); cur = []; curW = 0;
        }
        // 原文里有空格的地方优先断行：若当前行已接近目标权重，就在 push 前收行，
        // 这样 "今天有什么事吗 没事可以午休一会" 会在空格处折，而不是拦腰切断 "没事"。
        // 关键：只有"在这里断比加进 t 更接近 target"时才早断；否则让 t 进来由 canCloseNow
        // 处理 —— 修复 "I need you, I need you" 在 curW=1.0 处误断成 "I need" / "you, I need you"。
        if (t.leadingSpace && cur.length > 0 && lines.length + 1 < N) {
            const remainingLines = N - lines.length - 1;
            const tokensFromHere = tokens.length - i;
            if (tokensFromHere > remainingLines && curW >= target * 0.6) {
                const distNow = Math.abs(curW - target);
                const distAfter = Math.abs(curW + t.weight - target);
                if (distAfter >= distNow) {
                    lines.push(cur); cur = []; curW = 0;
                }
            }
        }
        cur.push(t); curW += t.weight;
        const canCloseNow =
            lines.length + 1 < N &&
            curW >= target - 0.25 &&
            (tokens.length - i - 1) >= (N - lines.length - 1);
        if (canCloseNow) {
            lines.push(cur); cur = []; curW = 0;
        }
    }
    if (cur.length) lines.push(cur);

    // 行首接续标点挪回上一行，保留原字幕的标点。
    for (let i = 1; i < lines.length; i++) {
        while (lines[i].length && CONTINUING_PUNCTUATION.test(lines[i][0].text)) {
            lines[i - 1].push(lines[i].shift());
        }
        if (!lines[i].length) { lines.splice(i, 1); i--; }
    }
    return lines;
}

const CONTINUING_PUNCTUATION = /^[，、。．！？；：,.!?;:]$/;

// 沿用歌映字幕页的权重均分，实际 Canvas 宽度决定最少需要几行。
export function balancedLines(text, limit, maxLines, measure) {
    if (measure(text) <= limit) return [text];
    const tokens = tokenize(text);
    const maximum = Math.min(tokens.length, maxLines);
    for (let count = 2; count <= maximum; count++) {
        const lines = splitLinesTokens(tokens, count).map(joinTokens);
        if (lines.every(line => measure(line) <= limit)) return lines;
    }
    return null;
}
