import SwiftUI

@main
struct TestLoginApp: App {
    var body: some Scene {
        WindowGroup { RootView() }
    }
}

struct RootView: View {
    @State private var user = ""
    @State private var password = ""
    @State private var signedInUser: String?
    @State private var changing = false
    @State private var current = ""
    @State private var newPassword = ""

    var body: some View {
        NavigationStack {
            Form {
                if let u = signedInUser {
                    if changing {
                        Section("Change password") {
                            SecureField("Current password", text: $current)
                                .textContentType(.password)
                                .accessibilityIdentifier("tl-current")
                            SecureField("New password", text: $newPassword)
                                .textContentType(.newPassword)
                                .accessibilityIdentifier("tl-new")
                            Button("Save") {
                                current = ""; newPassword = ""; changing = false
                            }
                            .accessibilityIdentifier("tl-save")
                        }
                    } else {
                        Section {
                            Text("Signed in as \(u)")
                            Button("Change password") { changing = true }
                                .accessibilityIdentifier("tl-change")
                            Button("Sign out") {
                                signedInUser = nil; user = ""; password = ""
                            }
                            .accessibilityIdentifier("tl-signout")
                        }
                    }
                } else {
                    Section {
                        TextField("Username", text: $user)
                            .textContentType(.username)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("tl-user")
                        SecureField("Password", text: $password)
                            .textContentType(.password)
                            .accessibilityIdentifier("tl-password")
                        Button("Sign in") {
                            if !user.isEmpty && !password.isEmpty {
                                signedInUser = user; password = ""
                            }
                        }
                        .accessibilityIdentifier("tl-signin")
                    }
                }
            }
            .navigationTitle(signedInUser == nil ? "Sign in" : "Test Login")
        }
    }
}
