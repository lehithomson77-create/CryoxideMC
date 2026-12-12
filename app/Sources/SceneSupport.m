// CryoxideMC: with the scene lifecycle (SceneSupport.swift), a UIWindow made with only a frame
// belongs to no scene and never shows. Horizon's window comes from winit 0.30, which makes it
// that way (initWithFrame:), so a window made without a scene joins the app's window scene.
#import <UIKit/UIKit.h>
#import <objc/runtime.h>

static UIWindowScene *CryoxideWindowScene(void) {
    UIWindowScene *fallback = nil;
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]) continue;
        if (scene.activationState == UISceneActivationStateForegroundActive) return (UIWindowScene *)scene;
        if (!fallback) fallback = (UIWindowScene *)scene;
    }
    return fallback;
}

@implementation UIWindow (CryoxideScene)

+ (void)load {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        Method original = class_getInstanceMethod(self, @selector(initWithFrame:));
        Method replacement = class_getInstanceMethod(self, @selector(cryoxide_initWithFrame:));
        method_exchangeImplementations(original, replacement);
    });
}

- (instancetype)cryoxide_initWithFrame:(CGRect)frame {
    UIWindow *window = [self cryoxide_initWithFrame:frame]; // the original initWithFrame:
    if (window && !window.windowScene && NSThread.isMainThread) {
        UIWindowScene *scene = CryoxideWindowScene();
        if (scene) {
            window.windowScene = scene;
            window.frame = scene.coordinateSpace.bounds;
        }
    }
    return window;
}

@end
