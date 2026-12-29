# Значки клиентов

Исходники взяты из [Lobe Icons](https://github.com/lobehub/lobe-icons/tree/c71762f85b4eb965f369de91a1063cd5cebbd623/packages/static-svg/icons) из ревизии `c71762f85b4eb965f369de91a1063cd5cebbd623`. Сохранена [лицензия MIT](LICENSE) LobeHub. Названия и обозначения сервисов принадлежат соответствующим правообладателям. Наличие значка не означает партнёрства с сервисом.

| Клиент | Исходный SVG |
| --- | --- |
| Codex | openai.svg |
| Antigravity | antigravity-color.svg |
| Claude Code | claude-color.svg |
| Grok | grok.svg |
| Kimi | kimi-color.svg |
| DeepSeek | deepseek-color.svg |

Варианты для двух тем и семи размеров генерирует Rust-скрипт [build.rs](../../build.rs). Он строит изображения в четырёхкратном масштабе по каждой оси и усредняет покрытие до целевого размера. Во время работы приложения SVG не загружаются. Для Codex выбран одноцветный знак OpenAI. Собственный значок [Barlets](../barlets.svg) рисуется отдельно.
