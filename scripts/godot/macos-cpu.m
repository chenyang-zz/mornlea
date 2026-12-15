// Godot selects OpenGL before it loads GDExtensions. Only the opt-in
// macOS launcher loads this selector, and only into its own editor process.
#import <AppKit/AppKit.h>
#import <OpenGL/CGLRenderers.h>
#import <objc/runtime.h>

typedef id (*FormatInitializer)(id, SEL, const NSOpenGLPixelFormatAttribute *);
static FormatInitializer initializeFormat;

static id cpuFormat(id object, SEL selector, const NSOpenGLPixelFormatAttribute *request __unused) {
    // Pin the same profile and buffer sizes as Godot 4.7.2's macOS window.
    const NSOpenGLPixelFormatAttribute attributes[] = {
        NSOpenGLPFARendererID, kCGLRendererGenericFloatID,
        NSOpenGLPFADoubleBuffer, NSOpenGLPFAClosestPolicy,
        NSOpenGLPFAOpenGLProfile, NSOpenGLProfileVersion3_2Core,
        NSOpenGLPFAColorSize, 32, NSOpenGLPFADepthSize, 24,
        NSOpenGLPFAStencilSize, 8, 0
    };
    NSOpenGLPixelFormat *format = initializeFormat(object, selector, attributes);
    GLint accelerated = 1;
    [format getValues:&accelerated forAttribute:NSOpenGLPFAAccelerated forVirtualScreen:0];
    if (!format || accelerated) {
        fprintf(stderr, "Apple software OpenGL is unavailable.\n");
        exit(1);
    }
    return format;
}

__attribute__((constructor)) static void selectCPU(void) {
    unsetenv("DYLD_INSERT_LIBRARIES");
    Method init = class_getInstanceMethod([NSOpenGLPixelFormat class], @selector(initWithAttributes:));
    if (!init) {
        fprintf(stderr, "NSOpenGLPixelFormat is unavailable.\n");
        exit(1);
    }
    initializeFormat = (FormatInitializer)method_setImplementation(init, (IMP)cpuFormat);
}
