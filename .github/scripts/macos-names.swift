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
    if read(element, kAXRoleAttribute) as? String == "AXTextField",
       read(element, kAXFocusedAttribute) as? Bool == true,
       let title = read(element, kAXTitleAttribute) as? String {
        print("Focused field: " + title)
    }
    if read(element, kAXIdentifierAttribute) as? String == "match-count",
       read(element, kAXFocusedAttribute) as? Bool == true,
       let title = read(element, kAXTitleAttribute) as? String {
        print("Focused match count: " + title)
    }
    // Compare the native index with the position in the title VoiceOver reads.
    if read(element, kAXRoleAttribute) as? String == "AXRow",
       read(element, kAXFocusedAttribute) as? Bool == true,
       let index = read(element, "AXIndex") as? NSNumber,
       let title = read(element, kAXTitleAttribute) as? String,
       let position = title.split(separator: ",").last {
        print("Focused library row: \(index.intValue),\(position)")
    }
    // A help string can contain the page too. Request actual text from the
    // focused field so that a description alone cannot pass the reader check.
    if read(element, kAXFocusedAttribute) as? Bool == true,
       let length = read(element, kAXNumberOfCharactersAttribute) as? Int, length > 0 {
        var range = CFRange(location: 0, length: min(length, 128))
        var value: CFTypeRef?
        if let request = AXValueCreate(.cfRange, &range),
           AXUIElementCopyParameterizedAttributeValue(
               element, kAXStringForRangeParameterizedAttribute as CFString, request, &value
           ) == .success, let text = value as? String {
            for line in text.split(whereSeparator: { $0.isNewline }) {
                print("Focused text range: " + String(line))
            }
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
