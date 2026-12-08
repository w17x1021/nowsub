/**
 * wrap-lines
 * ---------------------------------------------------------------
 * 把一段文本 tokenize 成 CJK 字 / 拉丁单词 / 数字串，然后贪心均分到 N 行，
 * 让每行宽度尽量均衡，避免「一行十几个字、下一行只剩一个字」。
 *
 * 算法来自 /html/bubble.html（漫画对话框），这里抽出给任意主题使用。
 */

// 汉字 / 日文 / 韩文 / 中日韩标点 / 全角 —— 每字权重 1
// 其它（ASCII 字母/数字/半角标点）连续串当成一个"词"，权重 = 字符数 × 0.5
// （CJK 字体里 ASCII 字形 ≈ 0.5em，CJK ≈ 1em。"I" 和 "internationalization"
// 不能都按 0.5 算总账，否则 splitter 以为均衡，实际英文那行物理宽度暴涨 ——
// max-width:pre 检测下整条会突出气泡）
const CJK_RE = /[\u3000-\u303f\u3040-\u309f\u30a0-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7af\uff00-\uffef]/;

export function tokenize(text) {
    const out = [];
    let buf = '';
    let pendingSpace = false;  // 记下「上一个字符是空白」，下一个实义字符需要前置一个空格
    const flush = () => {
        if (buf) {
            out.push({
                text: buf,
                weight: buf.length * 0.5,
                kind: 'word',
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
            out.push({ text: ch, weight: 1, kind: 'cjk', leadingSpace: pendingSpace && out.length > 0 });
            pendingSpace = false;
        } else {
            buf += ch;
        }
    }
    flush();
    return out;
}

export function joinTokens(tokens) {
    let s = '';
    for (let i = 0; i < tokens.length; i++) {
        const t = tokens[i];
        if (i > 0) {
            // 显式空格（原文里带的）优先保留 —— 否则 CJK 夹着的空格会在 tokenize 里被吃掉
            if (t.leadingSpace) s += ' ';
            // 两个"词"（拉丁/数字/符号串）之间兜底一个空格 —— 兼容老调用链没带 leadingSpace 的情况
            else if (tokens[i - 1].kind === 'word' && t.kind === 'word') s += ' ';
        }
        s += t.text;
    }
    return s;
}

/**
 * 当存在单个 word token 权重超过 per-line target 时，仅拆分该超长 token
 * 仍可能让最后一行只剩一个单字（贪心算法把剩余小 token 全挤到最后）。
 * 此时把全部 word token 打散成逐字符 token（每 ASCII 字符 weight=0.5），
 * 让贪心算法有足够细的粒度去均衡各行。
 * 仅处理 kind==='word'（CJK 单字权重 1 不会超 target；emotion 不应拆）。
 */
function flattenWordTokensIfImbalanced(tokens, target) {
    const maxW = tokens.reduce((m, t) => t.kind === 'word' ? Math.max(m, t.weight) : m, 0);
    if (maxW <= target * 1.05) return tokens;

    // 打散全部 word token 到逐字符
    const out = [];
    for (const t of tokens) {
        if (t.kind !== 'word') {
            out.push(t);
            continue;
        }
        for (let i = 0; i < t.text.length; i++) {
            out.push({
                text: t.text[i],
                weight: 0.5,
                kind: 'char',
                leadingSpace: i === 0 ? t.leadingSpace : false,
            });
        }
    }
    return out;
}

/**
 * 贪心均分 tokens 到 N 行。保证每行都有 token，且每行权重接近 total/N。
 * @returns {Array<Array<Object>>}  每行 token 数组
 */
export function splitLinesTokens(tokens, N, options = {}) {
    if (!tokens.length) return [];
    if (N <= 1 || tokens.length <= 1) return [tokens.slice()];
    if (tokens.length <= N) return tokens.map(t => [t]);

    const total = tokens.reduce((s, t) => s + t.weight, 0);
    const target = total / N;
    // 气泡等旧调用保持原有均衡策略；歌词 PV 可要求英文单词绝不拆分。
    if (!options.preserveWords) {
        tokens = flattenWordTokensIfImbalanced(tokens, target);
    }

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

    // 除首行外，每行开头若是 逗号 / 顿号 / 句号（全角或半角）全部弹掉
    // —— 避免「人话被切到下一行后，接续标点孤零零顶在行首」的视觉断尾
    for (let i = 1; i < lines.length; i++) {
        while (lines[i].length && LEADING_PUNCT_DROP.test(lines[i][0].text)) {
            lines[i].shift();
        }
        if (!lines[i].length) { lines.splice(i, 1); i--; }
    }
    return lines;
}

const LEADING_PUNCT_DROP = /^[，、。．,.]$/;

/**
 * 贪心均分 tokens 到 N 行 —— 字符串版（兼容旧调用）
 * @returns {string[]}  每行合并后的字符串
 */
export function splitLines(tokens, N) {
    return splitLinesTokens(tokens, N).map(joinTokens);
}

/**
 * 根据总权重推荐行数：权重越大行数越多，避免单行过长。
 * perLine: 每行期望权重上限（默认 10 ≈ 10 个汉字 或 20 个英文字符）。
 */
export function suggestLineCount(tokens, perLine = 10, max = 5) {
    const total = tokens.reduce((s, t) => s + t.weight, 0);
    if (total <= perLine) return 1;
    return Math.min(max, Math.ceil(total / perLine));
}

/**
 * 便捷入口：给一段文本做均衡换行，返回 "\n" 连接的结果。
 * 只保留纯文本场景，富文本（包含 <img> 等）不走这里。
 */
export function balanceText(text, { perLine = 10, max = 5 } = {}) {
    const clean = String(text).replace(/\s+/g, ' ').trim();
    const tokens = tokenize(clean);
    if (tokens.length <= 1) return clean;
    const n = suggestLineCount(tokens, perLine, max);
    return splitLines(tokens, n).join('\n');
}

/**
 * 智能分行入口 —— 所有需要像素宽度约束的分行场景统一走这里。
 * 先用权重贪心均分，再逐行验证像素宽度；若超宽则加行重试。
 *
 * @param {Array} tokens   tokenize() 的输出
 * @param {number} maxWidth 每行最大像素宽度
 * @param {Function} measureLine (lineTokens) => pixelWidth
 * @param {Object} options
 * @param {number} options.maxLines 行数硬上限（默认 6）
 * @returns {Array<Array>} 分行后的 token 数组
 */
export function wrapLines(tokens, maxWidth, measureLine, { maxLines = 6 } = {}) {
    if (!tokens.length) return [[]];

    const totalWidth = measureLine(tokens);
    const startN = Math.max(1, Math.min(maxLines, Math.ceil(totalWidth / maxWidth)));

    for (let N = startN; N <= maxLines; N++) {
        const lines = splitLinesTokens(tokens, N);
        if (lines.every(l => measureLine(l) <= maxWidth)) return lines;
    }

    // 兜底：maxLines 行，即使超宽也接受
    return splitLinesTokens(tokens, maxLines);
}
