# 本机字幕翻译模块

桌面程序从运行目录的 `components/translation/local.tr.nowsub` 加载本机翻译模块。单独部署核心时也可将 `nowsub_translate_local.dll` 放在 `modules/local.tr.nowsub`。模块按识别结果里的语言选择已启动的本机翻译服务。遇到未知语种、服务不可用、超时或无有效译文时，字幕保留原文。

| 识别语言 | 默认方向 | 现有服务默认端口 | 可选端口环境变量 |
| --- | --- | --- | --- |
| 中文 | 中 → 日 | 8090 | `NOWSUB_ZH_JA_PORT` |
| 日语 | 日 → 中 | 8091 | `NOWSUB_JA_ZH_PORT` |
| 粤语 | 粤 → 中 | 8085 | `NOWSUB_YUE_ZH_PORT` |
| 中文 | 中 → 英（指定方向或目标 `en`） | 8092 | `NOWSUB_ZH_EN_PORT` |
| 英语 | 英 → 中 | 8093 | `NOWSUB_EN_ZH_PORT` |

API 调用仅限 IPv4 回环。中英双向使用 Bergamot INT8，模型按方向保存在 `models/translation/<direction>` 中。桌面程序从相应目录启动 `components/translation/bergamot/nowsub-translate-bergamot.exe <direction> <port>`。中日双向使用 Marian ONNX 服务。粤语使用 CPU 版 llama.cpp 提供的 HY-MT 推理接口。

命令行指定 `--translator local --target-language auto` 使用默认方向。用 `ja`、`zh` 或 `en` 可限制译文语言。
