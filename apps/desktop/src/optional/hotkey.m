#import <Carbon/Carbon.h>
#import <AppKit/AppKit.h>
static EventHotKeyRef key;
static EventHandlerRef handler;
static NSRunningApplication *previous;
extern void toolbox_panel_pressed(void);
static OSStatus pressed(EventHandlerCallRef next, EventRef event, void *data) {
    (void)next; (void)data;
    EventHotKeyID identity;
    if (GetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,NULL,sizeof(identity),NULL,&identity)!=noErr ||
        identity.signature!='tbcp' || identity.id!=1 || !key) return eventNotHandledErr;
    toolbox_panel_pressed();
    return noErr;
}
int toolbox_bind(int code) {
    if (!code) {
        if (key) UnregisterEventHotKey(key);
        key=NULL;
        if (handler) RemoveEventHandler(handler);
        handler=NULL;
        return 0;
    }
    if (!handler) {
        EventTypeSpec type={kEventClassKeyboard,kEventHotKeyPressed};
        if (InstallApplicationEventHandler(&pressed,1,&type,NULL,&handler)!=noErr) return -1;
    }
    EventHotKeyID id={'tbcp',1};
    EventHotKeyRef candidate=NULL;
    UInt32 modifiers=cmdKey | (code==1 ? shiftKey : optionKey);
    OSStatus err=RegisterEventHotKey(code==3?kVK_ANSI_C:kVK_ANSI_V,modifiers,id,GetApplicationEventTarget(),0,&candidate);
    if (err==noErr) {
        if (key) UnregisterEventHotKey(key);
        key=candidate;
    }
    return err;
}
void toolbox_focus(int restore) {
    if (!restore) previous=NSWorkspace.sharedWorkspace.frontmostApplication;
    else {
        if (previous && !previous.terminated) [previous activateWithOptions:0];
        previous=nil;
    }
}

// Only a user-chosen manifest can supply an offline package directory.
char *toolbox_optional_manifest(void) {
    @autoreleasepool {
        NSOpenPanel *panel=[NSOpenPanel openPanel];
        panel.message=@"请选择与插件 ZIP 放在一起的签名清单 stable.json";
        panel.allowsMultipleSelection=NO;
        panel.canChooseDirectories=NO;
        panel.canChooseFiles=YES;
        if ([panel runModal]!=NSModalResponseOK || !panel.URL.isFileURL) return NULL;
        return strdup(panel.URL.fileSystemRepresentation);
    }
}
void toolbox_optional_free(char *s) { free(s); }
