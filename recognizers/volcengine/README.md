# 火山引擎豆包语音识别

构建 `nowsub-asr-volcengine`，将动态库作为 `modules/volcengine.asr.nowsub` 安装。选择 `--recognizer volcengine` 后，NowSub！会把语音片段发给火山引擎识别。默认的 SenseVoice 仍在本机运行。

- 推荐用环境变量 `NOWSUB_VOLC_API_KEY` 鉴权。旧版控制台用 `NOWSUB_VOLC_APP_KEY` 和 `NOWSUB_VOLC_ACCESS_KEY`，也可沿用旧程序的 `DOUBAO_APP_KEY` 和 `DOUBAO_ACCESS_KEY`。
- `NOWSUB_VOLC_RESOURCE_ID` 指定账号已开通的流式语音资源，也可沿用 `DOUBAO_RESOURCE_ID`。新版 API Key 默认使用 `volc.seedasr.sauc.duration`，旧版鉴权默认使用 `volc.bigasr.sauc.duration`。
- 模块接收 NowSub！的 16 kHz 单声道音频片段。指定优先语言时使用火山引擎对应的语种码，自动模式省略语种字段。服务响应设有 4 秒超时。

[火山引擎一句话识别接口](https://docs.volcengine.com/docs/doubao-voice/unidirectional-streaming-automatic-speech-recognition-websocket?lang=zh)
