// Print every name, description, value and help an app's windows give to assistive technology.
// Usage: macos-names PID
import ApplicationServices

func read(_ element: AXUIElement, _ attribute: String) -> CFTypeRef? {
    var value: CFTypeRef?
    AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
    return value
}

func walk(_ element: AXUIElement) {
    for attribute in [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXHelpAttribute] {
        if let text = read(element, attribute) as? String, !text.isEmpty {
            print(text)
        }
    }
    for child in read(element, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        walk(child)
    }
}

guard AXIsProcessTrusted() else {
    print("No permission to read other apps' windows")
    exit(1)
}
let app = AXUIElementCreateApplication(pid_t(CommandLine.arguments[1])!)
// Like a screen reader: until one asks, Hanni's window describes nothing.
let asked = AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
let windows = read(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
print("[\(windows.count) windows, request \(asked.rawValue)]")
windows.forEach(walk)
