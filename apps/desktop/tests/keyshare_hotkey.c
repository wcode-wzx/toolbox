// Run from a Mac desktop. Register the real shortcut briefly but never dispatch
// system keyboard input. Construct pressed/released events only in this process.
#include <assert.h>
#include "../src/keyshare_hotkey.c"

static int count;
void toolbox_keyshare_switch(void) {
    ++count;
}

static OSStatus deliver(UInt32 kind, UInt32 number) {
    EventRef event = NULL;
    EventHotKeyID id = {'tbks',number};
    assert(CreateEvent(NULL,kEventClassKeyboard,kind,0,kEventAttributeNone,&event) == noErr);
    assert(SetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,
                             sizeof(id),&id) == noErr);
    OSStatus result = handleKey(NULL,event,NULL);
    ReleaseEvent(event);
    return result;
}

int main(void) {
    OSStatus rc = toolbox_keyshare_bind(true);
    if (rc) {
        fprintf(stderr,"Could not register Fn+Tab (%d)\n",rc);
        return 1;
    }
    UInt32 current = generation;
    assert(toolbox_keyshare_bind(true) == 0 && generation == current);
    assert(deliver(kEventHotKeyReleased,current) == noErr);
    assert(deliver(kEventHotKeyPressed,current) == noErr);
    assert(deliver(kEventHotKeyPressed,current) == noErr);
    assert(count == 0);
    assert(deliver(kEventHotKeyReleased,current) == noErr);
    assert(deliver(kEventHotKeyReleased,current) == noErr);
    assert(count == 1);
    assert(toolbox_keyshare_bind(false) == 0);
    assert(!entry && !handler);
    assert(deliver(kEventHotKeyPressed,current) == eventNotHandledErr);
    assert(toolbox_keyshare_bind(true) == 0);
    assert(deliver(kEventHotKeyPressed,current) == eventNotHandledErr);
    assert(count == 1);
    assert(toolbox_keyshare_bind(false) == 0);
    return 0;
}
