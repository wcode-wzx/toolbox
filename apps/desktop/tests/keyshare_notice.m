// Exercise the real AppKit views and timers without showing a false switch on the desktop.
#import <AppKit/AppKit.h>
#include <assert.h>

static int presentations;
@interface NSPanel (KeyshareNoticeTest)
- (void)recordPresentation;
@end
@implementation NSPanel (KeyshareNoticeTest)
- (void)recordPresentation { ++presentations; }
@end
#define orderFrontRegardless recordPresentation
#import "../src/keyshare_notice.m"
#undef orderFrontRegardless

static void runFor(NSTimeInterval seconds) {
    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:seconds]];
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        toolbox_keyshare_notice(false);
        assert(!notice && !presentations);
        toolbox_keyshare_notice(true);
        NSPanel *first = notice;
        assert(first && !first.canBecomeKeyWindow && first.ignoresMouseEvents);
        assert((first.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0);
        assert(NSContainsRect(pointerScreen().visibleFrame, first.frame));
        assert(first.collectionBehavior & NSWindowCollectionBehaviorFullScreenAuxiliary);
        NSView *view = first.contentView;
        int labels = 0;
        for (NSView *item in view.subviews) {
            if (![item isKindOfClass:NSTextField.class]) continue;
            assert(item.fittingSize.width <= NSWidth(item.frame));
            ++labels;
        }
        assert(labels == 2);
        if (argc == 2) {
            [view layoutSubtreeIfNeeded];
            NSBitmapImageRep *image = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
            [view cacheDisplayInRect:view.bounds toBitmapImageRep:image];
            NSData *png = [image representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            assert([png writeToFile:[NSString stringWithUTF8String:argv[1]] atomically:YES]);
        }
        toolbox_keyshare_notice(true);
        assert(first == notice && presentations == 1);
        runFor(0.8);
        toolbox_keyshare_notice(false);
        assert(!notice);
        toolbox_keyshare_notice(true);
        assert(notice && first != notice && presentations == 2);
        runFor(1.6);
        assert(notice); // the previous timer cannot dismiss this panel
        runFor(1.1);
        assert(!notice);
        toolbox_keyshare_notice(true);
        assert(!notice && presentations == 2);
        toolbox_keyshare_notice(false);
    }
    return 0;
}
