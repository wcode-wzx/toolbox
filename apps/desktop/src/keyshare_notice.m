#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

// AppKit coordinates follow the pointer's display, even when Toolbox is hidden.
static NSScreen *pointerScreen(void) {
    NSPoint pointer = NSEvent.mouseLocation;
    for (NSScreen *screen in NSScreen.screens) {
        if (NSPointInRect(pointer, screen.frame)) return screen;
    }
    return NSScreen.mainScreen;
}

static NSPanel *makeNotice(NSRect visible) {
    NSRect frame = NSMakeRect(round(NSMidX(visible) - 116), NSMaxY(visible) - 98, 232, 74);
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = YES;
    panel.ignoresMouseEvents = YES;
    panel.hidesOnDeactivate = NO;
    panel.excludedFromWindowsMenu = YES;
    panel.level = NSStatusWindowLevel;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorTransient |
        NSWindowCollectionBehaviorIgnoresCycle;

    NSVisualEffectView *hud = [[NSVisualEffectView alloc] initWithFrame:panel.contentView.bounds];
    hud.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    hud.material = NSVisualEffectMaterialHUDWindow;
    hud.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    hud.state = NSVisualEffectStateActive;
    hud.wantsLayer = YES;
    hud.layer.cornerRadius = 17;
    hud.layer.masksToBounds = YES;
    hud.layer.borderWidth = 1;
    hud.layer.borderColor = [NSColor colorWithWhite:1 alpha:0.15].CGColor;
    panel.contentView = hud;

    NSImageView *icon = [[NSImageView alloc] initWithFrame:NSMakeRect(16, 16, 42, 42)];
    icon.wantsLayer = YES;
    icon.layer.cornerRadius = 12;
    icon.layer.backgroundColor = [NSColor colorWithSRGBRed:0.91 green:0.29 blue:0.11 alpha:1].CGColor;
    icon.image = [NSImage imageWithSystemSymbolName:@"display" accessibilityDescription:nil];
    icon.symbolConfiguration = [NSImageSymbolConfiguration configurationWithPointSize:20
        weight:NSFontWeightSemibold];
    icon.contentTintColor = NSColor.whiteColor;
    [hud addSubview:icon];

    NSTextField *title = [NSTextField labelWithString:@"键鼠已切到 Ubuntu"];
    title.font = [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold];
    title.textColor = NSColor.whiteColor;
    title.frame = NSMakeRect(70, 38, 150, 21);
    [hud addSubview:title];
    NSTextField *hint = [NSTextField labelWithString:@"按 Fn + Tab 返回 Mac"];
    hint.font = [NSFont systemFontOfSize:13];
    hint.textColor = [NSColor colorWithWhite:1 alpha:0.8];
    hint.frame = NSMakeRect(70, 15, 150, 19);
    [hud addSubview:hint];
    return panel;
}

// Main thread only. Repeated status delivery must not extend or replay the HUD.
static NSPanel *notice;
static bool controllingUbuntu;

void toolbox_keyshare_notice(bool remote) {
    if (remote == controllingUbuntu) return;
    controllingUbuntu = remote;
    if (!remote) {
        [notice orderOut:nil];
        notice = nil;
        return;
    }
    NSScreen *screen = pointerScreen();
    if (!screen) return;
    NSPanel *panel = makeNotice(screen.visibleFrame);
    notice = panel;
    [panel orderFrontRegardless];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        // A quick return and re-entry may have already created a new panel.
        if (notice != panel) return;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *animation) {
            animation.duration = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion ? 0 : 0.18;
            panel.animator.alphaValue = 0;
        } completionHandler:^{
            [panel orderOut:nil];
            if (notice == panel) notice = nil;
        }];
    });
}
