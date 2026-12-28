# 文本去重开发说明

[transform.ts](transform.ts) 使用 AssemblyScript。修改行比较规则时同步更新 [cases.json](cases.json) 和用户说明。保留空行、结尾换行、大小写、空格、中文和表情符号的回归测试。

按 [SDK 指南](../../sdk/README.md) 运行本地检查。发布前更新 [plugin.json](plugin.json) 的版本及版本记录。发布包由流水线生成，无需提交二进制文件。
