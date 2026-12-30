//! The host grants only capabilities compiled into the local manifest.
//! A remote store listing is never a source of authority.
use super::PluginManifest;

pub fn description(id: &str) -> Option<&'static str> {
    Some(match id {
        "clipboard" => "读取和写入系统剪贴板，识别前台应用以排除敏感来源",
        "local-history" => "在本机保存加密历史，使用钥匙串保管密钥",
        "global-hotkey" => "注册全局快捷键，在其他应用中触发插件操作",
        "input-sharing" => "切到 Ubuntu 后拦截键鼠输入并通过 SSH 转发",
        "clipboard-sharing" => "开启后通过 SSH 双向同步新复制的文字和图片",
        "ssh" => "读取 SSH 配置并连接远程主机",
        "network" => "检测代理、建立隧道并配置远程网络服务",
        "camera" => "连接相机并导入照片",
        "credentials" => "读取和保存账号或设备凭据",
        "background-sync" => "在窗口隐藏时同步照片",
        "workspace" => "备份、切换和恢复本机工作区",
        "processes" => "检查和管理 Codex 进程",
        "local-network" => "访问本机代理和网络配置",
        "diagnostics" => "执行 DNS 和网络连通性检测",
        "cache-cleanup" => "将确认的垃圾移入废纸篓，单独确认后清理容器构建缓存",
        "filesystem" => "按限定范围扫描本机缓存、项目、安装包和大文件",
        _ => return None,
    })
}

pub fn allows(manifest: &PluginManifest, command: &str) -> bool {
    let Some((id, action)) = command.split_once('_') else {
        return false;
    };
    if id != manifest.id {
        return false;
    }
    let required: &[&str] = match (id, action) {
        ("keyshare", "disconnect" | "switch" | "status" | "access") => {
            &["ssh", "input-sharing", "global-hotkey"]
        }
        ("keyshare", "connect" | "clipboard") => {
            &["ssh", "input-sharing", "global-hotkey", "clipboard-sharing"]
        }
        ("clipboard", "action") => &["clipboard", "local-history", "global-hotkey"],
        ("cache", "scan" | "cancel" | "reveal") => &["filesystem"],
        ("cache", "clean") => &["filesystem", "cache-cleanup"],
        ("health", "action" | "overview") => &["local-network", "diagnostics"],
        ("codex", "action") => &["credentials", "workspace", "processes"],
        ("frameport", "action") => &["camera", "credentials", "background-sync"],
        ("frameport", "fullscreen") => &["camera"],
        (
            "proxygo",
            "list_hosts" | "host_states" | "scan_ssh_config" | "choose_ssh_config"
            | "import_ssh_hosts" | "save_host" | "delete_host",
        ) => &["ssh"],
        ("proxygo", "detect_proxies" | "test_proxy_target") => &["network"],
        (
            "proxygo",
            "start_tunnel"
            | "stop_tunnel"
            | "close_stream"
            | "test_ssh"
            | "check_remote_port"
            | "docker_compose_config"
            | "docker_config"
            | "apply_shell"
            | "remove_shell"
            | "mirror_operation"
            | "overview",
        ) => &["ssh", "network"],
        _ => return false,
    };
    required
        .iter()
        .all(|cap| manifest.capabilities.contains(cap))
}
