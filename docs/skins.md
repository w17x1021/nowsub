# NowSub！字幕皮肤

发布文件使用 `名称-v0.1.123.skin.nowsub` 的格式，版本与包内清单一致。文件为 ZIP，根目录包含 `manifest.json`，并在其中指定横向矩形 PNG 或 WebP 封面。导入后，NowSub！在用户的 `skins/` 库目录保存独立副本，同名文件自动编号。把皮肤包拖进字幕浮窗或设置窗体时，会从已入库的副本应用皮肤。

```json
{
  "schema": 1,
  "id": "example.clear-outline",
  "name": "清晰描边",
  "names": { "en": "Clear Outline", "ja": "くっきり縁取り" },
  "version": "0.1.123",
  "author": { "name": "作者", "link": "https://example.com/author" },
  "link": "https://example.com/skin",
  "preview": "cover.png",
  "style": { "outline": 7, "textColor": "#f5fcff" },
  "settings": [
    {
      "key": "edge",
      "label": "描边粗细",
      "type": "range",
      "min": 0,
      "max": 16,
      "step": 1,
      "default": 7,
      "styleKey": "outline"
    }
  ]
}
```

`id` 是长期稳定的皮肤标识，升级时继续使用。可选的 `names` 用语言标签指定显示名称，例如 `en`、`ja` 或 `en-US`。设置列表和托盘菜单优先匹配界面语言的完整标签，其次匹配主语言，缺项时显示 `name`。匹配忽略大小写，`name` 始终必填。作者链接可选，皮肤链接使用 HTTPS。封面宽度应大于高度，最大 2048×1536，文件不超过 768 KiB。

旧包的 `settings` 仍可提供 `styleKey` 的默认值。样式由皮肤清单决定，字号、字距、行高和维持时间统一在「字幕排版」页设置。 字号可设为 50%–150%。以 900 × 300 窗体为参考，100% 对应 50 px，随窗体宽高一起缩放。

清单可选填 `background`，指向包内的横向静态 PNG 或 WebP。背景上限为 2048 × 512、45 KiB，建议使用带透明外边缘的图像，并给字幕留出中央阅读区。图片会随字幕缓动出现和消失。带对话框的字幕字号以 900 × 300 窗体为基准，随窗体宽高缩放。

默认按可用高度等比缩放两侧装饰，并横向拉伸中部铺满；窄窗会留出字幕阅读区。每种语言限制为一行，过长时保留该行后半段。设置顶层 `"backgroundFill": true` 可让较高的对话框占满窗体。渲染时对四角等比缩放，拉伸中间和直边，原文和译文可在阅读区内换行。适合装饰集中于四角、边缘中段平直的素材。

可用 `backgroundScale` 为紧凑对话框预留更多高度，取值 1–4，字号仍由全局排版决定。`backgroundInsets` 可为左右两侧分别设置最小留白，例如 `[0.28, 0.12]`。两个值分别是窗体宽度的比例，范围均为 0–0.45。

可用 `backgroundSlices` 指定伸缩切线，按左、上、右、下的顺序填写占原图尺寸的比例。切线应穿过无装饰的区域。同一轴两端的占比之和须小于 1。启用 `backgroundFill` 时会同时使用横向和纵向切线，紧凑对话框只使用左右切线。

如需随皮肤加载字体，在 `style.font` 填写字体名称。清单顶层 `fontResource` 可指向包内的 WOFF2 文件（最大 8 MiB），桌面端应用皮肤时直接读取该字体。把字体许可随包提供。

`fontFile` 可指定字体文件的 HTTPS 地址，供网页源使用，也可用于只提供远程字体的皮肤。字体服务器须允许跨域访问，推荐使用固定版本的 WOFF2，亦可使用 TTF。应用皮肤时才请求字体，加载期间或下载失败时使用本机字体。

`style.hue` 可指定皮肤主色，使用 0–255 的整数色相。主色用于整套设置界面的配色。

所有皮肤默认同时渲染原文和译文。原文在上，译文采用同一套样式并缩小字号。译文到达前，下方预留区域用原文占位。译文到达后就地替换，两段文字随同一条字幕一起清除。

本机设置页可用 `window.nowsub.skin.get()` 和 `window.nowsub.skin.subscribe(callback)` 读取当前皮肤与列表。

`skins/strawberry-milk` 保存了「草莓奶油」的清单、对话框、封面、WOFF2 和字体许可。将清单、清单引用的两张 WebP 图片、字体和许可放入 ZIP 根目录，即可生成 `草莓奶油-v0.1.6.skin.nowsub`。源目录里的 PNG 保留为原图。皮肤使用 [荆南麦圆体](https://github.com/maoken-fonts/KNMaiyuan)（SIL OFL 1.1）。

「月夜来信」「薄荷汽水」「蜂蜜布丁」「星轨协议」的源文件分别位于 `skins/moon-letter`、`skins/mint-soda` 、`skins/honey-pudding` 和 `skins/starrail-protocol`。将各自目录中的文件压缩到 ZIP 根目录。三款分别使用宋体、微软正黑体和楷体，由系统提供。字号、字距和行高以「字幕排版」页的设置为准。

打包「樱雨物语」时，将 `skins/sakura-story` 的清单和两张 WebP 图片，与 `skins/strawberry-milk` 中的 `KNMaiyuan-Regular.woff2` 和 `OFL.txt` 一起放入 ZIP 根目录，命名为 `樱雨物语-v0.1.3.skin.nowsub`。

「群聊气泡」使用左侧群头像和浅蓝消息气泡显示实时字幕。将 `skins/group-chat` 中的清单和两张图片压缩到 ZIP 根目录，命名为 `群聊气泡-v0.1.0.skin.nowsub`，即可拖入 NowSub！使用。

「命令提示行」用深色终端面板、`>` 和闪烁的块状光标显示字幕。中文和日文都逐字出现，识别追加文字时继续输入。译文到达后在第二行显示。系统开启减少动态效果时，字幕直接显示并使用常亮光标。

清单顶层的 `"terminal": true` 启用终端面板与打字动画。将 `skins/terminal` 中的文件压缩到 ZIP 根目录，命名为 `命令提示行-v0.1.0.skin.nowsub`，即可导入支持该样式的 NowSub！。皮肤内附 [缝合像素字体](https://github.com/TakWolf/fusion-pixel-font/releases/tag/2026.11.10) 的等宽 12px 字体及许可。

## 网页皮肤

从 NowSub！0.2.25 起，可以在字幕浮窗的皮肤列表选择网页皮肤。清单使用 `"schema": 2`，并用 `"web": "web/index.html"` 指定 UTF-8 的 HTML 入口。保留普通皮肤的 ID、名称、版本、作者、链接和封面。HTML、CSS、JavaScript、图片和字体放在 ZIP 内的 `web/` 目录，通过相对路径引用。网页在沙盒中运行，可读取包内资源和接收字幕。NowSub 的设置接口和外部网络请求隔离在沙盒之外。

网页监听 `message`，检查发送者为父窗口和来源为 `https://app.nowsub.invalid`。例如，在网页里用下面的代码订阅字幕，让 CSS 控制显示：

```js
const caption = document.querySelector('#caption');
window.addEventListener('message', event => {
  if (event.source !== window.parent || event.origin !== 'https://app.nowsub.invalid') return;
  const frame = event.data;
  if (frame?.type !== 'nowsub:caption' || frame.version !== 1) return;
  caption.textContent = frame.lines.join('\n');
});
```

- `lines` 依次包含原文和译文，空数组表示清除。若 `placeholder` 为真，后续行是等待翻译时的占位。
- `lang` 是原文语言标签，未知时为 `null`。`final` 指示本次文字是否已定稿，`preview` 指示是否为预览。
- `sequence` 在收到新的字幕消息时增加，同一序号可能因排版或显示状态变化重复收到。`layout` 提供当前字号 `size`、字距 `letterSpacing`、行高 `lineHeight` 和覆盖字体 `fontOverride`。网页可在字幕元素上应用指定的字体名称，并在值为 `null` 或缺省时恢复自己的字体样式。

OBS 网页源和 Spout2 使用清单的常规 `style` 和背景配置显示字幕。网页的动画和排版在字幕浮窗内执行。

需要透明浮窗时，保持 HTML 和 body 背景透明。如果页面声明配色模式，使用 `<meta name="color-scheme" content="light dark">`，让框架内外选用同一模式。

「漫画对话框」将[歌映的漫画气泡](https://www.utae.cn/asr/bubble.html)作为包内网页，在字幕浮窗内绘制 SVG 气泡和显示译文。OBS 网页源和 Spout2 通过清单顶层的 `"bubble": true` 绘制白底黑边气泡，并采用 `style` 中的黑色字幕。将 `skins/bubble` 中的文件压缩到 ZIP 根目录并保留 `web/` 目录，命名为 `漫画对话框-v0.2.3.skin.nowsub` 即可导入。
