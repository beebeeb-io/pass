import XCTest
import UIKit
@testable import Beebeeb_Pass

/// Review A2: the editor's masked fields are plain text fields (no "Save Password?"), so the app refuses third-party
/// keyboards, hides the text from accessibility and the edit menu, and the Website rule takes a host without a scheme.
@MainActor
final class EditorGuardTests: XCTestCase {
    func testDelegateRefusesThirdPartyKeyboards() {
        let d = PassAppDelegate()
        XCTAssertFalse(d.application(UIApplication.shared, shouldAllowExtensionPointIdentifier: .keyboard))
    }

    func testDelegateAllowsOtherExtensionPoints() {
        let d = PassAppDelegate()
        let share = UIApplication.ExtensionPointIdentifier(rawValue: "com.apple.share-services")
        XCTAssertTrue(d.application(UIApplication.shared, shouldAllowExtensionPointIdentifier: share))
    }

    /// The running app really has the delegate (the adaptor is installed), so iOS asks it.
    func testAppAnswersForTheKeyboardExtensionPoint() {
        let d = UIApplication.shared.delegate
        XCTAssertNotNil(d)
        XCTAssertEqual(d?.application?(UIApplication.shared, shouldAllowExtensionPointIdentifier: .keyboard), false)
    }

    func testWebsiteRule() {
        let copy = "Enter the full address, for example https://crm.northwind.studio."
        // valid: a host, a host with a path, http(s)
        XCTAssertNil(ItemEditor.websiteError("github.com"))
        XCTAssertNil(ItemEditor.websiteError("login.github.com/orgs/x"))
        XCTAssertNil(ItemEditor.websiteError("https://crm.northwind.studio"))
        // not valid, same copy: a space, a single word, another scheme
        XCTAssertEqual(ItemEditor.websiteError("crm northwind"), copy)
        XCTAssertEqual(ItemEditor.websiteError("northwind"), copy)
        XCTAssertEqual(ItemEditor.websiteError("ftp://files.northwind.studio"), copy)
    }

    func testWebsiteRuleEdges() {
        XCTAssertNil(ItemEditor.websiteError(""))
        XCTAssertNil(ItemEditor.websiteError("  "))
        XCTAssertNil(ItemEditor.websiteError("localhost"))
        XCTAssertNil(ItemEditor.websiteError("localhost:3000/app"))
        XCTAssertNil(ItemEditor.websiteError("http://localhost:3000"))
        XCTAssertNil(ItemEditor.websiteError("HTTPS://Crm.Northwind.Studio/a?b=1"))
        XCTAssertNil(ItemEditor.websiteError("github.com:8443"))
        for bad in ["https://northwind", "mailto:anna@northwind.studio", "javascript:alert(1)", "anna@northwind.studio",
                    "github.", ".com", "https://", "file:///etc/hosts", "otpauth://totp/x.y"] {
            XCTAssertNotNil(ItemEditor.websiteError(bad), bad)
        }
    }

    /// Masked text never reaches accessibility or the edit menu; Paste stays.
    func testMaskedFieldHidesItsText() {
        let f = MaskedTextField()
        f.text = "throwaway-value"
        XCTAssertEqual(f.accessibilityValue, "15 characters")
        XCTAssertFalse(f.accessibilityValue?.contains("throwaway") ?? true)
        for a in [#selector(UIResponderStandardEditActions.copy(_:)), #selector(UIResponderStandardEditActions.cut(_:)),
                  #selector(UIResponderStandardEditActions.select(_:)), #selector(UIResponderStandardEditActions.selectAll(_:)),
                  Selector(("_share:")), Selector(("_define:")), Selector(("_translate:"))] {
            XCTAssertFalse(f.canPerformAction(a, withSender: nil), "\(a)")
        }
    }
}
