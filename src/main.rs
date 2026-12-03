mod asar;
mod gui;
mod injector;
mod patcher;
mod plugins;
mod presets;

use eframe::egui;
use gui::AgyToolApp;
use injector::{
    hot_inject_via_cdp, hot_remove_via_cdp, inspect_hud_state, install_composer_hud,
    restore_stock_asar,
};
use patcher::{execute_patch_operations, inspect_all_binaries, ContextMode, PromptPatch};
use plugins::{
    detect_node, inspect_all_plugins, inspect_permission_optimization, install_all_plugins,
    plugins_root_dir, run_plugin_smoke_checks, uninstall_all_plugins,
};
use presets::{discover_presets, match_binary_to_preset, resolve_preset};

fn print_cli_status() {
    let presets = discover_presets();
    let node = detect_node();

    println!("=========================================================================");
    println!(" AGY-TOOL v2.0 // центр плагинов Antigravity, панель состояния и диагностика языкового сервера");
    println!("=========================================================================");

    println!("\n▶ Среда работы плагинов (~/.gemini/config/plugins/)");
    println!("  Каталог установки: {}", plugins_root_dir().display());
    println!(
        "  Node.js: {} (PATH={}, версия={})",
        node.runnable_exe(),
        node.in_path,
        node.version.as_deref().unwrap_or("не обнаружен")
    );

    let perm = inspect_permission_optimization();
    println!(
        "  Предварительные разрешения: список разрешений codemode={}, доступ к каталогам и .gitignore без диалогов={}",
        perm.codemode_preauthorized, perm.non_workspace_and_gitignore_allowed
    );

    for p in inspect_all_plugins(&node) {
        let status = if !p.installed {
            "Не установлен"
        } else if !p.files_match {
            "Установлен (доступно обновление)"
        } else if p.enabled {
            "Включён (актуальная версия)"
        } else {
            "Установлен (отключён)"
        };
        println!("  - {:<18} [{}] -> {}", p.dir_name, status, p.install_dir.display());
    }

    println!("\n▶ Проверка бинарных файлов Antigravity");
    for bin in inspect_all_binaries() {
        println!("\n  ● {}", bin.label);
        println!("    Путь: {}", bin.path.display());
        if !bin.exists {
            println!("    [Не установлен]");
            continue;
        }
        println!(
            "    Резервная копия: {}",
            if bin.bak_exists {
                "Существует (backup/*.bak)"
            } else {
                "尚未创建 (首次修改时自动Резервная копия到 backup/)"
            }
        );
        let matched = match_binary_to_preset(&bin.slots, &presets).map(|p| p.name.as_str());
        println!("    Состояние системной подсказки: {}", bin.prompt_status_label(matched));
        println!(
            "    Размер embed.FS: {:.1} KB занято / {:.1} KB всего ({} слотов шаблонов)",
            bin.active_slot_bytes as f64 / 1024.0,
            bin.total_slot_capacity as f64 / 1024.0,
            bin.slots.len()
        );
        for g in &bin.context_gates {
            println!(
                "    Ограничение контекста: [{}] ({} @0x{:X})",
                g.mode.label(),
                g.desc,
                g.offset
            );
        }
    }

    let hud = inspect_hud_state();
    println!("\n▶ Пакет интерфейса Antigravity Desktop (app.asar)");
    println!("  Путь: {}", hud.asar_path.display());
    println!("  версия: {}", if hud.app_version.is_empty() { "-" } else { &hud.app_version });
    println!("  Состояние: {}", hud.state.label());
    println!(
        "  Порт CDP: {}",
        hud.cdp_port
            .map(|p| format!("127.0.0.1:{} (в сети)", p))
            .unwrap_or_else(|| "не обнаружен活动端口".to_string())
    );
    println!();
}

fn print_help() {
    println!(
        "\
AGY-TOOL v2.0 — Центр расширений Antigravity (Codemode / Output Guard / 512K Rehydrate) и набор инструментов

Использование:
  agy-tool.exe                                  # Запустить отдельную компактную графическую панель (по умолчанию)
  agy-tool.exe --status | --inspect             # 只读扫描合规插件、Node 环境、内核与 HUD Состояние
  agy-tool.exe --install-plugins                # Установить и включить все 3 плагина (без изменения бинарных файлов)
  agy-tool.exe --uninstall-plugins              # Удалить все плагины и очистить config.json
  agy-tool.exe --check-plugins                  # Проверить MCP-рукопожатие и ответы Hook установленных плагинов
  agy-tool.exe --inject-hud                     # Внедрить HUD слева от Request Review внизу (старую верхнюю панель удалить автоматически)
  agy-tool.exe --hot-hud                        # Внедрить нижний HUD в работающие окна через CDP без записи на диск
  agy-tool.exe --restore-hud                    # Удалить HUD и восстановить исходный app.asar

Параметры устаревших бинарных патчей повышенного риска (读取同级 presets/ 目录，Резервная копия至 backup/):
  agy-tool.exe --prompt <preset|restore>        # Применить пресет из presets/ или восстановить оригинал через restore
  agy-tool.exe --context <512k|900k|restore>    # Отдельно изменить лимит контекстного окна
  agy-tool.exe --full                           # Разблокировать контекст 900K и внедрить нижний HUD (можно совместить с --prompt)
  agy-tool.exe --restore                        # 一键全部恢复官方默认Состояние"
    );
}

fn launch_gui(dump_ui_path: Option<String>) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AGY-TOOL v2.0 — Центр расширений и инструментов Antigravity")
            .with_inner_size([1060.0, 640.0])
            .with_min_inner_size([940.0, 580.0]),
        ..Default::default()
    };
    eframe::run_native(
        "agy-tool",
        options,
        Box::new(move |cc| Ok(Box::new(AgyToolApp::new(cc, dump_ui_path)))),
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || (args.len() == 1 && args[0] == "--gui") {
        if let Err(e) = launch_gui(None) {
            eprintln!("Не удалось запустить GUI: {}", e);
            std::process::exit(1);
        }
        return;
    }
    if args.len() == 2 && args[0] == "--dump-ui" {
        let _ = launch_gui(Some(args[1].clone()));
        return;
    }

    let mut inspect_only = false;
    let mut do_install_plugins = false;
    let mut do_uninstall_plugins = false;
    let mut do_check_plugins = false;
    let mut full_restore = false;
    let mut full_recommended = false;
    let mut preset_query: Option<String> = None;
    let mut restore_all_prompts = false;
    let mut context_mode: Option<ContextMode> = None;
    let mut do_inject_hud = false;
    let mut do_hot_hud = false;
    let mut do_restore_hud = false;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--inspect" | "-i" | "--status" | "--plugin-status" => {
                inspect_only = true;
            }
            "--install-plugins" => {
                do_install_plugins = true;
            }
            "--uninstall-plugins" => {
                do_uninstall_plugins = true;
            }
            "--check-plugins" => {
                do_check_plugins = true;
            }
            "--restore" | "--reset" => {
                full_restore = true;
            }
            "--full" | "--recommended" => {
                full_recommended = true;
            }
            "--inject-hud" | "--hud" => {
                do_inject_hud = true;
            }
            "--hot-hud" => {
                do_hot_hud = true;
            }
            "--restore-hud" => {
                do_restore_hud = true;
            }
            "--prompt" | "-p" => {
                i += 1;
                if let Some(val) = args.get(i) {
                    if matches!(
                        val.trim().to_ascii_lowercase().as_str(),
                        "0" | "restore" | "stock" | "reset"
                    ) {
                        restore_all_prompts = true;
                    } else {
                        preset_query = Some(val.clone());
                    }
                }
            }
            "--context" | "-c" => {
                i += 1;
                if let Some(val) = args.get(i) {
                    context_mode = ContextMode::from_cli_str(val);
                    if context_mode.is_none() {
                        eprintln!("Недопустимый параметр --context: {}", val);
                        std::process::exit(1);
                    }
                }
            }
            _ if a.starts_with("--prompt=") => {
                let val = &a["--prompt=".len()..];
                if matches!(
                    val.trim().to_ascii_lowercase().as_str(),
                    "0" | "restore" | "stock" | "reset"
                ) {
                    restore_all_prompts = true;
                } else {
                    preset_query = Some(val.to_string());
                }
            }
            _ if a.starts_with("--context=") => {
                let val = &a["--context=".len()..];
                context_mode = ContextMode::from_cli_str(val);
            }
            _ => {
                eprintln!("Неизвестный параметр: {} (справка: --help)", a);
                std::process::exit(1);
            }
        }
        i += 1;
    }

    if inspect_only {
        print_cli_status();
        return;
    }

    if do_install_plugins {
        let node = detect_node();
        match install_all_plugins(&node) {
            Ok(logs) => {
                for l in logs {
                    println!("{}", l);
                }
            }
            Err(e) => {
                eprintln!("✖ Не удалось установить плагины: {}", e);
                std::process::exit(1);
            }
        }
        for l in run_plugin_smoke_checks(&node) {
            println!("{}", l);
        }
        return;
    }

    if do_uninstall_plugins {
        match uninstall_all_plugins() {
            Ok(logs) => {
                for l in logs {
                    println!("{}", l);
                }
            }
            Err(e) => {
                eprintln!("✖ Не удалось удалить плагины: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    if do_check_plugins {
        let node = detect_node();
        for l in run_plugin_smoke_checks(&node) {
            println!("{}", l);
        }
        return;
    }

    let mut prompt_patch: Option<PromptPatch> = None;

    if full_recommended {
        context_mode = Some(ContextMode::Unlock900K);
        do_inject_hud = true;
    }

    if full_restore {
        restore_all_prompts = true;
        context_mode = Some(ContextMode::Stock);
        do_restore_hud = true;
    }

    if restore_all_prompts {
        prompt_patch = Some(PromptPatch::stock());
    } else if let Some(q) = preset_query {
        match resolve_preset(&q) {
            Ok(p) => prompt_patch = Some(p.to_patch()),
            Err(e) => {
                eprintln!("✖ {}", e);
                std::process::exit(1);
            }
        }
    }

    if prompt_patch.is_some() || context_mode.is_some() {
        match execute_patch_operations(prompt_patch.as_ref(), context_mode) {
            Ok(logs) => {
                for l in logs {
                    println!("{}", l);
                }
            }
            Err(e) => {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
    }

    if do_inject_hud {
        if full_recommended && !inspect_hud_state().asar_exists {
            println!("ℹ не обнаружен桌面版客户端 (app.asar)，已跳过桌面Состояние栏注入。");
        } else {
            match install_composer_hud() {
                Ok(logs) => {
                    for l in logs {
                        println!("{}", l);
                    }
                }
                Err(e) => {
                    eprintln!("✖ Не удалось внедрить HUD: {}", e);
                    std::process::exit(1);
                }
            }
        }
    }

    if do_hot_hud {
        match hot_inject_via_cdp() {
            Ok(n) => println!(
                "⚡ Замена через CDP завершена: в окнах ({}) удалена старая верхняя панель и добавлен нижний HUD слева от Request Review.",
                n
            ),
            Err(e) => {
                eprintln!("✖ Не удалось внедрить HUD через CDP: {}", e);
                std::process::exit(1);
            }
        }
    }

    if do_restore_hud {
        if full_restore && !inspect_hud_state().asar_exists {
            println!("ℹ не обнаружен桌面版客户端 (app.asar)，已跳过 app.asar 还原。");
        } else {
            match restore_stock_asar() {
                Ok(logs) => {
                    for l in logs {
                        println!("{}", l);
                    }
                }
                Err(e) => {
                    eprintln!("✖ Не удалось восстановить app.asar: {}", e);
                    std::process::exit(1);
                }
            }
            let _ = hot_remove_via_cdp();
        }
    }
}
