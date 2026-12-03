# Набор плагинов для расширения возможностей Antigravity (plugins/)

В этом каталоге находятся три независимых расширения, соответствующих официальным спецификациям Antigravity plugins, mcp_config.json, hooks.json и rules/AGENTS.md. Плагины не изменяют бинарные файлы и могут устанавливаться по отдельности или все вместе в ~/.gemini/config/plugins/ с автоматической горячей загрузкой. Требуется Node.js версии 18 или новее.

- [agy-codemode](./agy-codemode/): песочница параллельного выполнения на базе node:vm (codemode + batch_reads) и набор правил калибровки Argon.
- [agy-output-guard](./agy-output-guard/): автоматическое сохранение чрезмерно больших результатов инструментов после PostToolUse и свёртывание вывода до начала и конца текста (overwriteResult).
- [agy-rehydrate](./agy-rehydrate/): восстановление контекста после сжатия до 512K без потерь для Windows, Desktop, CLI, IDE и /fork (PreInvocation).
