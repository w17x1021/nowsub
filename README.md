[![NowSub！实时字幕，随声音出现。樱雨物语、初雪来信和命令提示行的循环演示](docs/readme-banner.gif)](https://nowsub.magiconch.com/)

# NowSub！实时字幕

NowSub！是一款 Windows 实时字幕工具。选好麦克风或音频通道，说话时就能在透明浮窗里看到字幕。默认在本机识别，也可以加上实时译文，把原文和译文一起放进 OBS。

[官网下载 Windows 版](https://nowsub.magiconch.com/) · [版本更新](https://nowsub.magiconch.com/updates/) · [GitHub 项目](https://github.com/itorr/nowsub)

## ⬇️ 下载（测试版）

本分支是**测试版**，在官方 0.2.29 基础上试验性地增加了 GPU 加速、OCR 弹幕窗等功能。

三种下载方式，**任选一种**即可（功能完全一样）：

| 方式 | 文件 | 适合谁 | 大小 |
| --- | --- | --- | --- |
| **① 安装程序**（推荐） | [NowSub-Setup-0.2.29.exe](release/NowSub-Setup-0.2.29.exe) | 想双击安装、自选目录、自动建快捷方式 | 25.9 MB |
| **② 完整压缩包** | [NowSub-0.2.29-custom.zip](release/NowSub-0.2.29-custom.zip) | 想手动解压、绿色便携 | 25.8 MB |
| **③ 单文件版** | [NowSub-Standalone.exe](release/NowSub-Standalone.exe) | 只要一个 exe，首次运行自动释放模块 | 59.6 MB |

**各方式说明：**

- **① 安装程序**：双击 → 选择安装目录 → 自动解压并创建桌面/开始菜单快捷方式 → 可直接启动。数据保存在安装目录内，卸载直接删文件夹。
- **② 完整压缩包**：解压到任意目录，双击 `启动NowSub.bat` 或 `NowSub.exe`。最轻量。
- **③ 单文件版**：下载一个 exe 放到任意空文件夹里运行即可。**首次启动会自动在同目录释放 `modules`、`bundled-skins`、`effects`**（约 105 MB），之后就是完整的绿色版。

> 也可以直接到 [Releases](https://github.com/w17x1021/nowsub/releases) 页面下载。

**主要改动**：语音识别 GPU 加速（CUDA）· 多档语音模型 · GPU 翻译引擎 · OCR 屏幕字幕识别 + 透明弹幕窗 · 双通道字幕布局

使用说明见 [NowSub-新功能说明.txt](release/NowSub-新功能说明.txt)。

## 第一次用

1. 打开 NowSub！，单击托盘图标或双击字幕浮窗，进入设置。
2. 在「语音识别」的「人声输入」里选麦克风或其他音源。首次使用时，按提示准备识别模型。
3. 向麦克风说话或播放所选音源，确认浮窗出现字幕。

## 常用操作

| 想做什么 | 去哪里 |
| --- | --- |
| 换麦克风、音源或识别语言 | [语音识别](docs/usage.md#语音识别) |
| 显示双语字幕 | [实时翻译](docs/usage.md#实时翻译) |
| 换皮肤、调字号和排版 | [皮肤与排版](docs/usage.md#皮肤与排版) |
| 把透明字幕放进 OBS | [网页源、窗口捕获和 Spout2](docs/usage.md#接入-obs) |
| 从声核或 VST3 宿主取音 | [声核 FX 与 VST3](docs/usage.md#声核-fx-与-vst3) |
| 查找设置、皮肤和模型文件 | [安装版与便携版](docs/usage.md#安装版与便携版) |

## 开发与制作

- [构建与打包](docs/development.md) · [贡献指南](CONTRIBUTING.md)
- [字幕 API](docs/api.md) · [模块接口](docs/modules.md)
- [本地模型与镜像](docs/models.md) · [制作字幕皮肤](docs/skins.md)
- [Apache-2.0 许可](LICENSE) · [第三方来源与模型](THIRD-PARTY.md)
