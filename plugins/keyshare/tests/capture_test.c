// Synthetic events stay in process. No event tap, cursor move or event posting.
#include <assert.h>
#include <string.h>
#include <ApplicationServices/ApplicationServices.h>
#include <Carbon/Carbon.h>

static CFMutableDictionaryRef desktop;
static int checks;
static CFDictionaryRef testSession(void) {
    return ++checks == 1 ? NULL : CFRetain(desktop);
}
static CGEventFlags testFlags;
static CGKeyCode pressedKey;
static bool fnDown;
static bool keyState(CGEventSourceStateID state, CGKeyCode code) {
    (void)state;
    return code == kVK_Function ? fnDown : code == pressedKey;
}
#define CGEventSourceFlagsState(state) testFlags
#define CGEventSourceKeyState keyState
#define CGSessionCopyCurrentDictionary testSession
#define CGEventSourceCounterForEventType(state,type) 42u
#define CGWarpMouseCursorPosition(position) ((void)(position))
#define CGDisplayShowCursor(display) ((void)(display))
#include "../src/capture.c"

static int idle(void *context, bool remote, uint8_t transfer) {
    assert(transfer == 0);
    int *ticks = context;
    assert(!remote);
    return ++*ticks < 5;
}

static void connection(void) {
    desktop = CFDictionaryCreateMutable(NULL,0,&kCFTypeDictionaryKeyCallBacks,
                                         &kCFTypeDictionaryValueCallBacks);
    assert(sessionState(NULL) == NO_SESSION);
    assert(sessionState(desktop) == NO_SESSION);
    CFDictionarySetValue(desktop,kCGSessionOnConsoleKey,kCFBooleanFalse);
    assert(sessionState(desktop) == NOT_CONSOLE);
    CFDictionarySetValue(desktop,kCGSessionOnConsoleKey,kCFBooleanTrue);
    assert(sessionState(desktop) == OK);
    int one = 1;
    CFNumberRef on = CFNumberCreate(NULL,kCFNumberIntType,&one);
    CFDictionarySetValue(desktop,kCGSessionOnConsoleKey,on);
    assert(sessionState(desktop) == OK);

    // Initial missing session is retried. No input channel is needed while idle.
    int ticks = 0;
    assert(ks_run(-1,-1,false,idle,&ticks) == OK);
    assert(ticks == 5 && checks >= 2);
    CFDictionarySetValue(desktop,CFSTR("CGSSessionScreenIsLocked"),on);
    ticks = 0;
    assert(ks_run(-1,-1,true,idle,&ticks) == LOCKED);
    CFRelease(on);
    CFRelease(desktop);
}

static void replyWake(void) {
    int fds[2];
    assert(pipe(fds) == 0);
    CFFileDescriptorRef fd = CFFileDescriptorCreate(NULL,fds[0],false,replyReady,NULL);
    assert(fd);
    CFRunLoopSourceRef source = CFFileDescriptorCreateRunLoopSource(NULL,fd,-1);
    assert(source);
    CFRunLoopAddSource(CFRunLoopGetCurrent(),source,kCFRunLoopDefaultMode);
    for (int i = 0; i < 3; i++) {
        CFFileDescriptorEnableCallBacks(fd,kCFFileDescriptorReadCallBack);
        assert(write(fds[1],"B",1) == 1);
        assert(CFRunLoopRunInMode(kCFRunLoopDefaultMode,0.5,false) == kCFRunLoopRunStopped);
        char byte;
        assert(read(fds[0],&byte,1) == 1 && byte == 'B');
    }
    CFRunLoopRemoveSource(CFRunLoopGetCurrent(),source,kCFRunLoopDefaultMode);
    CFRelease(source);
    CFFileDescriptorInvalidate(fd);
    CFRelease(fd);
    close(fds[0]);
    close(fds[1]);
}

static void switching(void) {
    Capture s = {.fd=-1};
    CGRect rect = CGRectMake(-1920, -300, 1920, 1080);
    assert(levelAt(rect, -300) == 0 && levelAt(rect, 779) == 65535);
    assert(landing(rect, true, 0).x == -1914);
    assert(landing(rect, false, 65535).x == -7);
    assert(landing(rect, true, levelAt(rect, 399)).y == 399);
    assert(!reachedEdge(&s,rect,-200));
    assert(reachedEdge(&s,rect,-1));
    assert(!reachedEdge(&s,rect,-1));
    assert(!reachedEdge(&s,rect,-7));
    assert(reachedEdge(&s,rect,-1));
    s.left = true;
    assert(!reachedEdge(&s,rect,-1914));
    assert(reachedEdge(&s,rect,-1920));
    assert(!reachedEdge(&s,rect,-1920));
    int fd[2];
    assert(pipe(fd) == 0);
    Capture t = {.fd=fd[1],.left=true,.entryLevel=65535,.transfer=255};
    beginTransfer(&t);
    t.left = false;
    t.entryLevel = -1;
    beginTransfer(&t);
    close(fd[1]);
    char msg[64]={0};
    assert(read(fd[0],msg,sizeof(msg)-1) > 0);
    assert(!strcmp(msg,"e -1 65535\ne 2 -1\n"));
    close(fd[0]);
    forward(NULL,kCGEventTapDisabledByUserInput,NULL,&s);
    forward(NULL,kCGEventTapDisabledByTimeout,NULL,&s);
    assert(s.failed == OK);
    s.remote = true;
    forward(NULL,kCGEventTapDisabledByTimeout,NULL,&s);
    assert(s.failed == TAP_TIMEOUT);
    s.failed = OK;
    forward(NULL,kCGEventTapDisabledByUserInput,NULL,&s);
    assert(s.failed == TAP_DISABLED);
    s.failed = OK;
    sendBytes(&s,"r\n",2);
    assert(s.failed == PIPE_CLOSED);
}

static void shortcut(void) {
    int fds[2];
    assert(pipe(fds) == 0);
    Capture s = {.fd=fds[1], .remote=true};
    const CGEventFlags fn = kCGEventFlagMaskSecondaryFn;
    assert(returnShortcut(kVK_Tab,fn));
    assert(returnShortcut(kVK_Tab,fn|kCGEventFlagMaskAlphaShift));
    assert(!returnShortcut(kVK_Tab,0));
    assert(!returnShortcut(kVK_Tab,fn|kCGEventFlagMaskCommand));
    assert(!returnShortcut(kVK_Tab,fn|kCGEventFlagMaskShift));
    assert(!returnShortcut(kVK_Space,fn));
    CGEventRef tab = CGEventCreateKeyboardEvent(NULL,kVK_Tab,true);
    assert(tab);
    CGEventSetFlags(tab,0);
    assert(!forward(NULL,kCGEventKeyDown,tab,&s));
    assert(!forward(NULL,kCGEventKeyUp,tab,&s));
    assert(s.remote && !s.releasedBy);
    CGEventSetFlags(tab,fn);
    assert(!forward(NULL,kCGEventKeyDown,tab,&s));
    assert(!s.remote && s.releasedBy == kVK_Tab);
    CGEventSetIntegerValueField(tab,kCGKeyboardEventAutorepeat,1);
    assert(!forward(NULL,kCGEventKeyDown,tab,&s));
    assert(!s.remote && s.releasedBy == kVK_Tab);
    CGEventSetFlags(tab,0); // release Fn first
    assert(!forward(NULL,kCGEventKeyUp,tab,&s));
    assert(!s.remote && !s.releasedBy && !s.failed);
    assert(forward(NULL,kCGEventKeyUp,tab,&s) == tab);
    // Both shortcuts must act on a single down event, without waiting
    // for key-up or requiring the autorepeat interval.
    s.remote = true;
    CGEventSetIntegerValueField(tab,kCGKeyboardEventAutorepeat,0);
    fnDown = true;
    assert(!forward(NULL,kCGEventKeyDown,tab,&s));
    assert(!s.remote && s.releasedBy == kVK_Tab);
    assert(!forward(NULL,kCGEventKeyUp,tab,&s));
    fnDown = false;
    CFRelease(tab);
    s.remote = true;
    CGEventRef esc = CGEventCreateKeyboardEvent(NULL,kVK_Escape,true);
    assert(esc);
    CGEventSetFlags(esc,kCGEventFlagMaskControl|kCGEventFlagMaskAlternate);
    assert(!forward(NULL,kCGEventKeyDown,esc,&s));
    assert(!s.remote && s.releasedBy == kVK_Escape);
    assert(!forward(NULL,kCGEventKeyUp,esc,&s));
    CFRelease(esc);
    s.remote = true;
    pressedKey = kVK_Tab;
    checkReturnKeys(&s);
    assert(s.remote);
    testFlags = fn;
    checkReturnKeys(&s);
    assert(!s.remote && s.releasedBy == kVK_Tab);
    s.remote = true;
    pressedKey = kVK_Escape;
    testFlags = kCGEventFlagMaskControl|kCGEventFlagMaskAlternate;
    checkReturnKeys(&s);
    assert(!s.remote && s.releasedBy == kVK_Escape);

    close(fds[1]);
    char buf[64]={0};
    assert(read(fds[0],buf,sizeof(buf)-1) > 0);
    assert(!strcmp(buf,"k 15 1\nk 15 0\nr\nr\nr\nr\nr\n"));
    close(fds[0]);
}

int main(void) {
    connection();
    replyWake();
    switching();
    shortcut();
    int fds[2];
    assert(pipe(fds) == 0);
    Capture s = {.fd=fds[1]};
    CGEventRef key = CGEventCreateKeyboardEvent(NULL, 0, true);
    assert(key);
    assert(forward(NULL,kCGEventKeyDown,key,&s) == key);
    s.remote = true;
    assert(!forward(NULL,kCGEventKeyDown,key,&s));
    CGEventSetIntegerValueField(key,kCGKeyboardEventAutorepeat,1);
    assert(!forward(NULL,kCGEventKeyDown,key,&s));
    CGEventSetIntegerValueField(key,kCGKeyboardEventAutorepeat,0);
    assert(!forward(NULL,kCGEventKeyUp,key,&s));
    CFRelease(key);
    CGEventRef mouse = CGEventCreateMouseEvent(NULL,kCGEventLeftMouseDown,CGPointZero,0);
    assert(mouse);
    assert(!forward(NULL,kCGEventLeftMouseDown,mouse,&s));
    CGEventSetIntegerValueField(mouse,kCGMouseEventDeltaX,-3);
    CGEventSetIntegerValueField(mouse,kCGMouseEventDeltaY,19);
    assert(!forward(NULL,kCGEventLeftMouseDragged,mouse,&s));
    assert(!forward(NULL,kCGEventLeftMouseUp,mouse,&s));
    CFRelease(mouse);
    assert(!s.failed);
    close(fds[1]);
    char buf[256]={0};
    assert(read(fds[0],buf,sizeof(buf)-1) > 0);
    assert(!strcmp(buf,"k 30 1\nk 30 0\nk 272 1\nm -3 19\nk 272 0\n"));
    close(fds[0]);
    return 0;
}
