import BeebeebWide
import SwiftUI
import UIKit
import QuickLook

// pass-ios-launch 124: an item's files. The editor (ItemEditorForm.swift) adds and removes them on Save; the item view
// lists them as PI-04 field rows (paperclip, name, size), opens one in Quick Look, shares it, and removes it after a
// confirmation. Encryption, the item entry and the stored file are core's (`PassSession.attach*`), offline and synced.

extension AppModel {
    var editorCanAttach: Bool { true }
    var editorCanTakePhoto: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }
    func editorCamera(_ onPhoto: @escaping (Data) -> Void) -> AnyView? {
        guard editorCanTakePhoto else { return nil }
        return AnyView(CameraPicker(onPhoto: onPhoto).ignoresSafeArea())
    }
    func editorFilesChanged() async { await loadItems() }
}

/// The camera, for a photo to attach: JPEG data, or a dismiss on Cancel.
struct CameraPicker: UIViewControllerRepresentable {
    let onPhoto: (Data) -> Void
    @Environment(\.dismiss) private var dismiss

    func makeCoordinator() -> Coordinator { Coordinator(onPhoto: onPhoto, dismiss: { dismiss() }) }
    func makeUIViewController(context: Context) -> UIImagePickerController {
        let c = UIImagePickerController()
        c.sourceType = .camera
        c.cameraCaptureMode = .photo
        c.delegate = context.coordinator
        return c
    }
    func updateUIViewController(_ c: UIImagePickerController, context: Context) {}

    @MainActor final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let onPhoto: (Data) -> Void
        let dismiss: () -> Void
        init(onPhoto: @escaping (Data) -> Void, dismiss: @escaping () -> Void) { self.onPhoto = onPhoto; self.dismiss = dismiss }
        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            if let image = info[.originalImage] as? UIImage, let data = image.jpegData(compressionQuality: 0.85) { onPhoto(data) } else { dismiss() }
        }
        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { dismiss() }
    }
}

/// Decrypted copies for Quick Look and the share sheet: one folder per open under tmp, complete file protection. Removed
/// when the preview or the share sheet closes, and before the next open.
enum AttachmentFiles {
    static var root: URL { FileManager.default.temporaryDirectory.appendingPathComponent("attachments", isDirectory: true) }

    static func write(_ data: Data, name: String) throws -> URL {
        let dir = root.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(safeName(name))
        try data.write(to: url, options: [.atomic, .completeFileProtection])
        return url
    }

    /// The stored name as a file name: no path separators, never empty or a dot name.
    static func safeName(_ name: String) -> String {
        let n = name.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return n.isEmpty || n == "." || n == ".." ? "file" : n
    }

    static func discard(_ url: URL?) {
        guard let url else { return }
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }
    /// Every decrypted copy. Also for app start, lock, sign-out and vault removal: the screens that clean up after
    /// themselves are gone by then.
    static func discardAll() { try? FileManager.default.removeItem(at: root) }

    /// A copy that was still being decrypted when Pass locked must not outlive the lock: nil, and the file is gone.
    static func keep(_ url: URL, whileOpen open: Bool) -> URL? {
        if open { return url }
        discard(url)
        return nil
    }
}

extension AppModel {
    /// The vault `s` belongs to is still open on screen.
    func isOpen(_ s: PassSession) -> Bool { session === s && stage == .unlocked }
}

struct SharedAttachment: Identifiable { let id = UUID(); let url: URL }

extension EditorAttachments {
    /// The person's words for a file that could not be opened.
    static func openMessage(_ e: Error) -> String {
        let m = message(e)
        if m == String(localized: "You're offline. Check your connection and try again.") { return m }
        return String(localized: "Couldn't open this file. Try again.", comment: "Attachments: the file could not be read or decrypted")
    }
}

/// The item view's files (lead 12-19: PI-04 field rows with a paperclip icon, name and size). Tap opens the file in Quick
/// Look (which also shares it); the share button shares it; swipe or the context menu removes it after a confirmation.
struct AttachmentRows: View {
    @Environment(\.bbWidth) private var width
    @EnvironmentObject var app: AppModel
    @Environment(\.theme) private var t
    let row: VaultItem
    let files: [PassAttachment]
    var canWrite = true
    @State private var opening: String?
    @State private var preview: URL?
    @State private var sharing: SharedAttachment?
    @State private var removing: PassAttachment?
    @State private var removingNow: String?
    @State private var failure: String?

    var body: some View {
        Section {
            ForEach(files) { f in fileRow(f) }
        } header: {
            Text("Attachments", comment: "Heading of an item's files").font(.footnote).fontWeight(.regular)
                .foregroundStyle(t.textSecondary).textCase(nil).accessibilityAddTraits(.isHeader)
        } footer: {
            if let failure { Text(verbatim: failure).foregroundStyle(t.redText).accessibilityIdentifier("attachment-error") }
        }
        .quickLookPreview($preview)
        .onChange(of: preview) { old, new in if new == nil { AttachmentFiles.discard(old) } }
        .bbSheet(item: $sharing, onDismiss: { AttachmentFiles.discardAll() }) { s in
            SettingsShareFile(url: s.url) { sharing = nil }
        }
        .confirmationDialog(removing.map { String(localized: "Remove \($0.name)?", comment: "Attachments: confirm removing a file; the file name") } ?? "",
                            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { f in
            Button(String(localized: "Remove file", comment: "Attachments: the confirm button that deletes a file"), role: .destructive) {
                Task { await remove(f) }
            }.accessibilityIdentifier("remove-file-confirm")
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("The file is deleted from this item. This can't be undone.", comment: "Attachments: what removing a file does")
        }
    }

    private func fileRow(_ f: PassAttachment) -> some View {
        let size = EditorAttachments.sizeText(f.size)
        let busy = opening == f.id || removingNow == f.id
        return HStack(spacing: 12) {
            Button { Task { await show(f, share: false) } } label: {
                HStack(spacing: 12) {
                    Image(systemName: "paperclip").foregroundStyle(t.textSecondary).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: f.name).font(.body).foregroundStyle(t.text).fitLines(3).multilineTextAlignment(.leading)
                        Text(verbatim: size).font(.footnote).foregroundStyle(t.textSecondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(busy)
            .accessibilityLabel(Text(verbatim: f.name))
            .accessibilityValue(Text(verbatim: size))
            .accessibilityHint(Text("Opens the file", comment: "VoiceOver hint of an attached file"))
            .accessibilityIdentifier("file-\(f.name)")
            if busy {
                ProgressView().frame(minWidth: 44, minHeight: 44).accessibilityIdentifier("file-busy")
            } else {
                IconButton(systemName: "square.and.arrow.up", label: Text("Share \(f.name)", comment: "VoiceOver: share an attached file; the file name"),
                           id: "share-file-\(f.name)") { Task { await show(f, share: true) } }
                    .foregroundStyle(t.textSecondary)
            }
        }
        .listRowBackground(width == .upright ? t.card : t.field)
        .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            if canWrite {
                Button(role: .destructive) { removing = f } label: { Label(String(localized: "Remove", comment: "Attachments: remove a file"), systemImage: "trash") }
                    .accessibilityIdentifier("remove-file-\(f.name)")
            }
        }
        .contextMenu {
            Button { Task { await show(f, share: false) } } label: { Label(String(localized: "Open", comment: "Attachments: open a file"), systemImage: "doc.text.magnifyingglass") }
            Button { Task { await show(f, share: true) } } label: { Label(String(localized: "Share", comment: "Attachments: share a file"), systemImage: "square.and.arrow.up") }
            if canWrite {
                Button(role: .destructive) { removing = f } label: { Label(String(localized: "Remove", comment: "Attachments: remove a file"), systemImage: "trash") }
            }
        }
        .accessibilityActions {
            if canWrite { Button(String(localized: "Remove \(f.name)", comment: "VoiceOver action: remove an attached file; the file name")) { removing = f } }
        }
    }

    /// Reads and decrypts the file through core, writes a protected temporary copy, and shows it (Quick Look) or shares it.
    private func show(_ f: PassAttachment, share: Bool) async {
        guard opening == nil else { return }
        opening = f.id; failure = nil
        defer { opening = nil }
        AttachmentFiles.discardAll()
        let s = app.session, vault = row.vaultId, item = row.id, id = f.id, name = f.name
        do {
            let written = try await Task.detached(priority: .userInitiated) { () throws -> URL in
                let data = try s.attachDownload(vaultId: vault, itemId: item, attachmentId: id)
                return try AttachmentFiles.write(data, name: name)
            }.value
            guard let url = AttachmentFiles.keep(written, whileOpen: app.isOpen(s)) else { return }
            if share { sharing = SharedAttachment(url: url) } else { preview = url }
        } catch {
            if app.editorRefused(error) { failure = app.error } else { failure = app.editorSignedOutCopy ?? EditorAttachments.openMessage(error) }
        }
    }

    /// Core removes the entry from the item first (saved), then the stored file; the item view reloads.
    private func remove(_ f: PassAttachment) async {
        removingNow = f.id; failure = nil
        defer { removingNow = nil }
        do {
            try await EditorAttachments.remove(session: app.session, vaultId: row.vaultId, itemId: row.id, attachmentId: f.id)
            await app.loadItems()
            UIAccessibility.post(notification: .announcement, argument: String(localized: "File removed", comment: "VoiceOver: an attached file was removed"))
        } catch {
            if app.editorRefused(error) { failure = app.error } else { failure = app.editorSignedOutCopy ?? EditorAttachments.message(error) }
        }
    }
}
