def desktop_display(allow_xwayland=False):
    """Restrict X11 to the SSH user's own active local graphical session."""
    import os
    import glob
    import subprocess

    def loginctl(*args):
        return subprocess.check_output(
            ["/usr/bin/loginctl", *args], text=True, timeout=1,
            stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL).strip()

    uid = str(os.getuid())
    session = loginctl("show-user", uid, "-p", "Display", "--value")
    if not session.isalnum():
        return None
    info = dict(line.split("=", 1) for line in loginctl(
        "show-session", session, "-p", "Type", "-p", "User", "-p", "Display",
        "-p", "Active", "-p", "Remote").splitlines())
    types = ("x11", "wayland") if allow_xwayland else ("x11",)
    if (info.get("Type") not in types or info.get("User") != uid or
            info.get("Active") != "yes" or info.get("Remote") != "no"):
        return None
    display = info.get("Display", "")
    if not display:
        # GDM sometimes leaves loginctl's Display empty. Do not guess among sessions.
        sockets = glob.glob("/tmp/.X11-unix/X[0-9]*")
        if len(sockets) != 1:
            return None
        display = ":" + os.path.basename(sockets[0])[1:]
    if display.startswith(":") and display[1:].isdigit():
        return display
    return None
