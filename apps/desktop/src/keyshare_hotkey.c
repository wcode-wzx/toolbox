// Called on the app main thread. Receive only the registered chord, never
// the user's other keystrokes. The worker intercepts Fn+Tab on the way back.
#include <Carbon/Carbon.h>

static EventHotKeyRef entry;
static EventHandlerRef handler;
static UInt32 generation;
static bool pressed;
extern void toolbox_keyshare_switch(void);

static OSStatus handleKey(EventHandlerCallRef next, EventRef event, void *context) {
    (void)next;
    (void)context;
    EventHotKeyID id;
    if (!entry || GetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,
            NULL,sizeof(id),NULL,&id) != noErr ||
            id.signature != 'tbks' || id.id != generation) return eventNotHandledErr;
    if (GetEventKind(event) == kEventHotKeyPressed) {
        pressed = true;
    } else if (pressed) {
        pressed = false;
        toolbox_keyshare_switch();
    }
    return noErr;
}

int toolbox_keyshare_bind(bool enable) {
    if (!enable) {
        if (entry) UnregisterEventHotKey(entry);
        if (handler) RemoveEventHandler(handler);
        entry = NULL;
        handler = NULL;
        pressed = false;
        return 0;
    }
    if (entry) return 0;
    if (!handler) {
        EventTypeSpec types[] = {{kEventClassKeyboard,kEventHotKeyPressed},
                                 {kEventClassKeyboard,kEventHotKeyReleased}};
        if (InstallApplicationEventHandler(handleKey,2,types,NULL,&handler) != noErr) return -1;
    }
    EventHotKeyID id = {'tbks',++generation};
    return RegisterEventHotKey(kVK_Tab,kEventKeyModifierFnMask,id,
        GetApplicationEventTarget(),kEventHotKeyExclusive,&entry);
}
