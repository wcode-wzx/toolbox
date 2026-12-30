// All callbacks, state changes and teardown run on the same private CFRunLoop.
#include <ApplicationServices/ApplicationServices.h>
#include <Carbon/Carbon.h>
#include <stdio.h>
#include <math.h>
#include <errno.h>
#include <unistd.h>

bool ks_access(bool prompt) {
    if (!prompt) return AXIsProcessTrusted();
    const void *key = kAXTrustedCheckOptionPrompt, *value = kCFBooleanTrue;
    CFDictionaryRef options = CFDictionaryCreate(NULL, &key, &value, 1, NULL, NULL);
    bool trusted = AXIsProcessTrustedWithOptions(options);
    CFRelease(options);
    return trusted;
}

// Apple virtual key -> Linux evdev code. Layout and text composition belong to Ubuntu.
static const uint8_t keys[128] = {
    [0]=30,[1]=31,[2]=32,[3]=33,[4]=35,[5]=34,[6]=44,[7]=45,[8]=46,[9]=47,
    [10]=86,[11]=48,[12]=16,[13]=17,[14]=18,[15]=19,[16]=21,[17]=20,
    [18]=2,[19]=3,[20]=4,[21]=5,[22]=7,[23]=6,[24]=13,[25]=10,[26]=8,
    [27]=12,[28]=9,[29]=11,[30]=27,[31]=24,[32]=22,[33]=26,[34]=23,
    [35]=25,[36]=28,[37]=38,[38]=36,[39]=40,[40]=37,[41]=39,[42]=43,
    [43]=51,[44]=53,[45]=49,[46]=50,[47]=52,[48]=15,[49]=57,[50]=41,
    [51]=14,[53]=1,[54]=126,[55]=125,[56]=42,[57]=58,[58]=56,[59]=29,
    [60]=54,[61]=100,[62]=97,[64]=187,[65]=83,[67]=55,[69]=78,[71]=69,
    [75]=98,[76]=96,[78]=74,[79]=188,[80]=189,[81]=117,[82]=82,[83]=79,
    [84]=80,[85]=81,[86]=75,[87]=76,[88]=77,[89]=71,[90]=190,[91]=72,
    [92]=73,[96]=63,[97]=64,[98]=65,[99]=61,[100]=66,[101]=67,[103]=87,
    [105]=183,[106]=186,[107]=184,[109]=68,[111]=88,[113]=185,[114]=110,
    [115]=102,[116]=104,[117]=111,[118]=62,[119]=107,[120]=60,[121]=109,
    [122]=59,[123]=105,[124]=106,[125]=108,[126]=103
};

// These codes are translated by capture_result in mac.rs.
typedef enum {
    OK = 0, NO_ACCESS = 1, NO_SESSION = 2, LOCKED = 3, SECURE_INPUT = 4,
    TAP_TIMEOUT = 5, TAP_DISABLED = 6, PIPE_CLOSED = 7, PIPE_FULL = 8,
    SOURCE_FAILED = 9, NOT_CONSOLE = 10, KEY_HELD = 11
} CaptureError;

typedef struct {
    int fd;
    bool left, remote, hidden;
    CGKeyCode releasedBy;
    CaptureError failed;
    double previousX, scrollX, scrollY, manualUntil;
    bool havePosition;
    uint8_t transfer;
    int entryLevel;
    CGPoint restore;
    CGDirectDisplayID display;
    uint32_t moves;
} Capture;

static void sendBytes(Capture *s, const char *line, size_t size) {
    // The SSH pipe is nonblocking. Never stall WindowServer or drop a key-up silently.
    ssize_t n;
    do {
        n = write(s->fd, line, size);
    } while (n < 0 && errno == EINTR);
    if (n != (ssize_t)size && !s->failed)
        s->failed = n < 0 && errno == EAGAIN ? PIPE_FULL : PIPE_CLOSED;
}

static void sendEvent(Capture *s, char op, int x, int y) {
    char line[40];
    int n = snprintf(line, sizeof(line), "%c %d %d\n", op, x, y);
    sendBytes(s, line, n);
}

static void local(Capture *s) {
    if (!s->remote) return;
    s->remote = false;
    sendBytes(s, "r\n", 2);
    CGWarpMouseCursorPosition(s->restore);
    if (s->hidden) CGDisplayShowCursor(s->display);
    s->scrollX = s->scrollY = 0;
    s->previousX = s->restore.x;
    s->havePosition = true;
    s->moves = CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,
                                                kCGEventMouseMoved);
}

static int flag(CFTypeRef value) {
    if (!value) return -1;
    if (CFGetTypeID(value) == CFBooleanGetTypeID()) return CFBooleanGetValue(value);
    int n = 0;
    if (CFGetTypeID(value) == CFNumberGetTypeID() &&
        CFNumberGetValue(value, kCFNumberIntType, &n)) return n != 0;
    return -1;
}

static CaptureError sessionState(CFDictionaryRef session) {
    if (!session) return NO_SESSION;
    CFTypeRef locked = CFDictionaryGetValue(session, CFSTR("CGSSessionScreenIsLocked"));
    if (locked && flag(locked) != 0) return LOCKED;
    int console = flag(CFDictionaryGetValue(session, kCGSessionOnConsoleKey));
    if (console < 0) return NO_SESSION;
    return console ? OK : NOT_CONSOLE;
}

static CaptureError checkSession(void) {
    CFDictionaryRef session = CGSessionCopyCurrentDictionary();
    CaptureError state = sessionState(session);
    if (session) CFRelease(session);
    return state;
}

// Use the same 16-bit vertical fraction on both desktops (top = 0).
static int levelAt(CGRect rect, double y) {
    double level = (y - CGRectGetMinY(rect)) / fmax(1, rect.size.height - 1);
    return (int)lround(fmax(0, fmin(1, level)) * 65535);
}

static CGPoint landing(CGRect rect, bool left, int level) {
    double x = left ? CGRectGetMinX(rect) + 6 : CGRectGetMaxX(rect) - 7;
    return CGPointMake(x, CGRectGetMinY(rect) + round(level * (rect.size.height - 1) / 65535));
}

// Only a fresh approach to the exposed edge triggers a switch. Moving along
// the edge or restoring the local cursor must never cause a round trip.
static bool reachedEdge(Capture *s, CGRect rect, double x) {
    bool outward = !s->havePosition || (s->left ? x < s->previousX : x > s->previousX);
    s->havePosition = true;
    s->previousX = x;
    return outward && (s->left ? x <= CGRectGetMinX(rect) : x >= CGRectGetMaxX(rect) - 1);
}

static void beginTransfer(Capture *s) {
    s->transfer = s->transfer == 255 ? 1 : s->transfer + 1;
    sendEvent(s,'e',s->left ? -s->transfer : s->transfer,s->entryLevel);
}

static bool held(bool manual) {
    for (int i=0; i<5; i++)
        if (CGEventSourceButtonState(kCGEventSourceStateHIDSystemState,i)) return true;
    for (int i=0; i<128; i++)
        if (i != kVK_CapsLock && !(manual && i == kVK_Function) &&
            CGEventSourceKeyState(kCGEventSourceStateHIDSystemState,i)) return true;
    return false;
}

// Local mode samples the pointer on movement only. It owns no event tap.
static bool switchRequested(Capture *s, CGPoint *center) {
    bool manual = s->manualUntil != 0;
    if (manual && CFAbsoluteTimeGetCurrent() >= s->manualUntil) {
        s->failed = KEY_HELD;
        return false;
    }
    uint32_t moves = CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,
                                                       kCGEventMouseMoved);
    if (!manual && moves == s->moves) return false;
    s->moves = moves;
    CGEventRef event = CGEventCreate(NULL);
    if (!event) {
        if (manual) s->failed = NO_SESSION;
        return false;
    }
    CGPoint p = CGEventGetLocation(event);
    CFRelease(event);
    uint32_t count;
    CGDirectDisplayID display;
    if (CGGetDisplaysWithPoint(p,1,&display,&count) || !count) {
        if (manual) s->failed = NO_SESSION;
        return false;
    }
    CGRect rect = CGDisplayBounds(display);
    if (!manual) {
        if (!reachedEdge(s,rect,p.x)) return false;
        CGPoint beyond = {s->left ? CGRectGetMinX(rect)-1 : CGRectGetMaxX(rect), p.y};
        CGDirectDisplayID neighbor;
        if (CGGetDisplaysWithPoint(beyond,1,&neighbor,&count) || count) return false;
    }
    // A button can be activated by Return while the key is still down.
    if (held(manual)) return false;
    s->manualUntil = 0;
    if (IsSecureEventInputEnabled()) {
        s->failed = SECURE_INPUT;
        return false;
    }
    s->display = display;
    s->entryLevel = manual ? -1 : levelAt(rect,p.y);
    s->restore = manual ? p : landing(rect,s->left,s->entryLevel);
    *center = CGPointMake(CGRectGetMidX(rect), CGRectGetMidY(rect));
    return true;
}

static bool returnShortcut(int code, CGEventFlags flags) {
    if (code == kVK_Escape)
        return (flags & kCGEventFlagMaskControl) && (flags & kCGEventFlagMaskAlternate);
    CGEventFlags modifiers = kCGEventFlagMaskControl | kCGEventFlagMaskAlternate |
        kCGEventFlagMaskShift | kCGEventFlagMaskCommand | kCGEventFlagMaskSecondaryFn;
    return code == kVK_Tab && (flags & modifiers) == kCGEventFlagMaskSecondaryFn;
}

static void returnToMac(Capture *s, CGKeyCode code) {
    // Restore the cursor and release the Ubuntu seat on the first key-down.
    // Suppress repeats of that one key until it is up, never delay the switch.
    s->releasedBy = code;
    local(s);
}

static void checkReturnKeys(Capture *s) {
    // The event tap catches short presses. Check the hardware state as well for
    // chords intercepted by macOS or delivered with missing modifier flags.
    CGEventSourceStateID hid = kCGEventSourceStateHIDSystemState;
    CGEventFlags flags = CGEventSourceFlagsState(hid);
    if (CGEventSourceKeyState(hid,kVK_Tab)) {
        if (CGEventSourceKeyState(hid,kVK_Function)) flags |= kCGEventFlagMaskSecondaryFn;
        if (returnShortcut(kVK_Tab,flags)) returnToMac(s,kVK_Tab);
    }
    if (s->remote && returnShortcut(kVK_Escape,flags) && CGEventSourceKeyState(hid,kVK_Escape))
        returnToMac(s,kVK_Escape);
}

static CGEventRef forward(CGEventTapProxy proxy, CGEventType type, CGEventRef e, void *context) {
    (void)proxy;
    Capture *s = context;
    if (!s->remote && s->releasedBy && (type == kCGEventKeyDown || type == kCGEventKeyUp) &&
        CGEventGetIntegerValueField(e,kCGKeyboardEventKeycode) == s->releasedBy) {
        if (type == kCGEventKeyUp) {
            s->releasedBy = 0;
            return NULL;
        }
        if (CGEventGetIntegerValueField(e,kCGKeyboardEventAutorepeat)) return NULL;
        s->releasedBy = 0;
    }
    if (!s->remote || s->failed) return e;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        s->failed = type == kCGEventTapDisabledByTimeout ? TAP_TIMEOUT : TAP_DISABLED;
        return e;
    }
    int code, button;
    switch (type) {
    case kCGEventKeyDown:
    case kCGEventKeyUp:
    case kCGEventFlagsChanged:
        code = (int)CGEventGetIntegerValueField(e, kCGKeyboardEventKeycode);
        if (type == kCGEventKeyDown && (code == kVK_Tab || code == kVK_Escape)) {
            CGEventFlags flags = CGEventGetFlags(e);
            if (code == kVK_Tab && CGEventSourceKeyState(kCGEventSourceStateHIDSystemState,kVK_Function))
                flags |= kCGEventFlagMaskSecondaryFn;
            if (returnShortcut(code,flags)) {
                returnToMac(s,(CGKeyCode)code);
                return NULL;
            }
        }
        if (code < 0 || code >= 128 || !keys[code]) break;
        if (type == kCGEventFlagsChanged) {
            if (code == 57) {
                sendEvent(s, 'k', keys[code], 1);
                sendEvent(s, 'k', keys[code], 0);
            } else {
                sendEvent(s, 'k', keys[code],
                          CGEventSourceKeyState(kCGEventSourceStateHIDSystemState,code));
            }
        } else if (!CGEventGetIntegerValueField(e, kCGKeyboardEventAutorepeat)) {
            sendEvent(s, 'k', keys[code], type == kCGEventKeyDown);
        }
        break;
    case kCGEventMouseMoved:
    case kCGEventLeftMouseDragged:
    case kCGEventRightMouseDragged:
    case kCGEventOtherMouseDragged:
        sendEvent(s, 'm', (int)CGEventGetIntegerValueField(e,kCGMouseEventDeltaX),
                  (int)CGEventGetIntegerValueField(e,kCGMouseEventDeltaY));
        break;
    case kCGEventScrollWheel: {
        bool continuous = CGEventGetIntegerValueField(e,kCGScrollWheelEventIsContinuous);
        s->scrollY += continuous ? CGEventGetDoubleValueField(e,kCGScrollWheelEventPointDeltaAxis1)/24
                                : CGEventGetIntegerValueField(e,kCGScrollWheelEventDeltaAxis1);
        s->scrollX -= continuous ? CGEventGetDoubleValueField(e,kCGScrollWheelEventPointDeltaAxis2)/24
                                : CGEventGetIntegerValueField(e,kCGScrollWheelEventDeltaAxis2);
        int x = (int)s->scrollX, y = (int)s->scrollY;
        if (x || y) sendEvent(s,'w',x,y);
        s->scrollX -= x;
        s->scrollY -= y;
        break;
    }
    default:
        button = (int)CGEventGetIntegerValueField(e,kCGMouseEventButtonNumber);
        if (button >= 0 && button < 5)
            sendEvent(s,'k',272+button,type == kCGEventLeftMouseDown ||
                      type == kCGEventRightMouseDown || type == kCGEventOtherMouseDown);
    }
    return NULL;
}

#define MASK(t) CGEventMaskBit(kCGEvent##t)
// Quartz can silently remove keyboard events from a combined mouse/keyboard
// mask. Check KeyDown alone so that the return shortcut will be available.
// These temporary taps are never attached to a run loop and receive no input.
static CGEventRef passthrough(CGEventTapProxy proxy, CGEventType type, CGEventRef e, void *context) {
    (void)proxy; (void)type; (void)context;
    return e;
}

static bool canTap(CGEventMask mask) {
    CFMachPortRef tap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap,
        kCGEventTapOptionDefault, mask, passthrough, NULL);
    if (!tap) return false;
    CFMachPortInvalidate(tap);
    CFRelease(tap);
    return true;
}

bool ks_can_capture(void) {
    return canTap(MASK(KeyDown)) && canTap(MASK(MouseMoved));
}

static void removeTap(CFMachPortRef tap, CFRunLoopSourceRef source) {
    if (source) {
        CFRunLoopRemoveSource(CFRunLoopGetCurrent(),source,kCFRunLoopDefaultMode);
        CFRelease(source);
    }
    if (tap) {
        CFMachPortInvalidate(tap);
        CFRelease(tap);
    }
}

// Wake the loop on edge replies. Rust remains the only reader of this pipe.
static void replyReady(CFFileDescriptorRef fd, CFOptionFlags flags, void *context) {
    (void)fd; (void)flags; (void)context;
    CFRunLoopStop(CFRunLoopGetCurrent());
}

// tick: 0 stop, 1 continue, 2 manual switch, 3 + vertical fraction for edge return.
int ks_run(int fd, int repliesFD, bool left, int (*tick)(void *, bool, uint8_t), void *context) {
    Capture s = {.fd=fd, .left=left};
    s.moves = CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,
                                               kCGEventMouseMoved);
    CGEventMask mask = MASK(KeyDown)|MASK(KeyUp)|MASK(FlagsChanged)|MASK(ScrollWheel)|
        MASK(MouseMoved)|MASK(LeftMouseDragged)|MASK(RightMouseDragged)|MASK(OtherMouseDragged)|
        MASK(LeftMouseDown)|MASK(LeftMouseUp)|MASK(RightMouseDown)|MASK(RightMouseUp)|
        MASK(OtherMouseDown)|MASK(OtherMouseUp);
    CFRunLoopRef loop = CFRunLoopGetCurrent();
    CFFileDescriptorRef replies = repliesFD < 0 ? NULL :
        CFFileDescriptorCreate(NULL,repliesFD,false,replyReady,NULL);
    CFRunLoopSourceRef wake = replies ? CFFileDescriptorCreateRunLoopSource(NULL,replies,-1) : NULL;
    if (wake) CFRunLoopAddSource(loop,wake,kCFRunLoopDefaultMode);
    CFMachPortRef tap = NULL;
    CFRunLoopSourceRef source = NULL;
    double checked = 0, missingSince = 0, movingUntil = 0;
    while (!s.failed) {
        if (s.remote) checkReturnKeys(&s);
        if (!s.remote && tap && !s.releasedBy) {
            removeTap(tap,source);
            tap = NULL;
            source = NULL;
        }
        int action = tick(context,s.remote,s.transfer);
        if (!action) break;
        if (s.remote && action >= 3) {
            CGRect rect = CGDisplayBounds(s.display);
            if (rect.size.width > 14 && rect.size.height > 1)
                s.restore = landing(rect,s.left,action-3);
            local(&s);
            continue;
        }
        double now = CFAbsoluteTimeGetCurrent();
        if (!s.remote && action == 2) s.manualUntil = now + 0.6;
        if (now-checked >= 0.3 || missingSince) {
            CaptureError state = checkSession();
            if (state == NO_SESSION && !s.remote) {
                // Wait out transient WindowServer changes without accepting input.
                s.manualUntil = 0;
                if (!missingSince) missingSince = now;
                if (now-missingSince < 1.5) { usleep(25000); continue; }
            }
            if (state) { s.failed = state; break; }
            if (s.remote && IsSecureEventInputEnabled()) { s.failed = SECURE_INPUT; break; }
            checked = now;
            missingSince = 0;
        }
        if (s.releasedBy) {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode,0.012,true);
            if (s.releasedBy && !CGEventSourceKeyState(kCGEventSourceStateHIDSystemState,s.releasedBy))
                s.releasedBy = 0;
            continue;
        }
        if (!s.remote) {
            CGPoint center;
            uint32_t previous = s.moves;
            if (!switchRequested(&s,&center)) {
                // Sample more frequently during motion, but not while idle.
                if (previous != s.moves) movingUntil = now + 0.050;
                usleep(now < movingUntil || s.manualUntil ? 3000 : 10000);
                continue;
            }
            s.failed = checkSession();
            if (s.failed) break;
            // Never attach a deliberately disabled tap to the run loop.
            // Create the active tap only as the user switches, destroy it on return.
            if (!canTap(MASK(KeyDown))) { s.failed = NO_ACCESS; break; }
            tap = CGEventTapCreate(kCGSessionEventTap,kCGHeadInsertEventTap,
                kCGEventTapOptionDefault,mask,forward,&s);
            if (!tap) { s.failed = NO_ACCESS; break; }
            source = CFMachPortCreateRunLoopSource(NULL,tap,0);
            if (!source) { s.failed = SOURCE_FAILED; break; }
            beginTransfer(&s);
            if (s.failed) break;
            CFRunLoopAddSource(loop,source,kCFRunLoopDefaultMode);
            s.remote = true;
            s.hidden = CGDisplayHideCursor(s.display) == kCGErrorSuccess;
            CGWarpMouseCursorPosition(center);
            continue; // publish the change before waiting for the next event
        }
        if (wake) CFFileDescriptorEnableCallBacks(replies,kCFFileDescriptorReadCallBack);
        CFRunLoopRunInMode(kCFRunLoopDefaultMode,0.012,false);
    }
    local(&s);
    removeTap(tap,source);
    if (wake) {
        CFRunLoopRemoveSource(loop,wake,kCFRunLoopDefaultMode);
        CFRelease(wake);
    }
    if (replies) {
        CFFileDescriptorInvalidate(replies);
        CFRelease(replies);
    }
    return s.failed;
}
