/**
 * 弹幕 / ASR 文字"谐音替换"
 * ---------------------------------------------------------------
 *  - 把听写或弹幕常见词换成更有趣的写法（如 去卫生间 → 趣味生煎）
 *  - 应用在文字进入渲染管线之前 —— 历史保存的也是替换后的
 *  - 默认表 + 运行时通过 addReplacement(from, to) 扩展
 *  - 不影响指令解析、看板内容（在调用方按需绕开）
 *
 * 在 DanmuApp / LatestApp / manga-comic ASR / bubble.html 共享
 */

export const TEXT_REPLACEMENTS = [
    ['去卫生间', '趣味生煎'],
];

export function applyReplacements(text) {
    if (!text || typeof text !== 'string') return text;
    let s = text;
    for (const [from, to] of TEXT_REPLACEMENTS) {
        if (typeof from === 'string') s = s.split(from).join(to);
        else if (from instanceof RegExp) s = s.replace(from, to);
    }
    return s;
}

export function addReplacement(from, to) {
    TEXT_REPLACEMENTS.push([from, to]);
}
