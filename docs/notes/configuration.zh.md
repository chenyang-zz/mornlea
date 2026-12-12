---
doc_id: configuration-guide
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: configuration.md
---
# 游戏配置

[English](configuration.md)

客户端和服务端读取 `os.UserConfigDir()/mornlea/config.json`，也可用 `--config <path>` 指定文件。默认文件不存在时使用内置值，不自动建文件。JSON 格式错误或版本未知会导致加载失败。

## 客户端设置

```json
{
  "version": 1,
  "audioVolume": 0.7,
  "texturePackPath": "packs/my-pack",
  "windowSize": "1280x720"
}
```

- `audioVolume` 的范围是 0 到 1。[设置页](../../packages/client/cmd/mornlea/app/app_settings.go)保存音量和支持的窗口尺寸后立即生效。
- `texturePackPath` 限单行，最多 1024 个 UTF-8 字节。相对路径以配置文件所在目录为起点。空路径使用内嵌材质。更换[材质包](../texture-packs.md)后重启客户端。
- `render` 控制视野、鼠标灵敏度、视距和远景。视距 `viewDistance` 只能在文件中修改，重启生效。`logging` 可配置默认日志级别和各模块的级别。

## 服务端与伙伴

`physics` 设置运动常量，`sim` 设置玩法参数。[局域网客户端](lan-server.zh.md)应使用相同值以保持预测一致。`fluidEnabled` 默认为 true，控制生成世界时是否注水。服务端忽略窗口、音频和图形设置。

省略 `ai.companions` 或留空会关闭伙伴功能。最多可添加四个伙伴，每个使用唯一名称和固定 UUID。Go 通过本机回环地址连接独立服务。

```json
{
  "version": 1,
  "ai": {
    "agentService": {
      "endpoint": "http://127.0.0.1:8080",
      "apiKeyEnv": "MORNLEA_AGENT_TOKEN"
    },
    "taskTimeoutMinutes": 10,
    "companions": [
      {
        "id": "550e8400-e29b-41d4-a716-446655440000",
        "name": "阿木",
        "persona": "沉稳、简短地回答。"
      }
    ]
  }
}
```

Python 服务使用[单独的 YAML](../../config.example.yaml)、一个工作进程和持久化 SQLite。模型配置放在服务端 YAML 中，密钥放在环境变量中。两个进程使用相同的本机令牌。运行服务前替换示例占位符。

```bash
export MORNLEA_AGENT_TOKEN='replace-with-random-local-token'
export MORNLEA_PROVIDER_KEY='replace-with-provider-key'
cd packages/agent
uv sync --locked
uv run mornlea-agent serve --config /absolute/path/to/agent.yaml
```

带认证的 `/readyz` 检查通过后启动游戏服务端。游戏服务端不会启动或监护 Python 进程。

## 调试面板

`--dev` 启用 [F3 面板](../../packages/client/cmd/mornlea/app/debug_panel.go)。无论是否开启面板，文件设置都生效。方向键选行，Enter 编辑或确认，Esc 取消编辑或关闭面板。联机时服务端参数只读。
