import AppKit
import SwiftUI

struct ActivationView: View {
    @ObservedObject var model: LicenseModel
    @FocusState private var keyFocused: Bool

    private var canActivate: Bool {
        !model.isBusy && !model.keyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        GeometryReader { geo in
            let size = geo.size
            let wide = size.width >= 860 && size.width >= size.height * 1.35
            let width = min(
                wide ? min(max(size.width * 0.7, 640), 820) : min(max(size.width * 0.5, 380), 460),
                size.width - 48
            )
            ZStack {
                AirlockTheme.windowBg.ignoresSafeArea()
                OnboardingGrid()
                card(wide: wide, width: width)
            }
            .frame(width: size.width, height: size.height)
        }
    }

    private func card(wide: Bool, width: CGFloat) -> some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        return Group {
            if wide {
                HStack(alignment: .top, spacing: 0) {
                    intro(titleSize: 24)
                        .padding(30)
                        .frame(width: width * 0.4, alignment: .topLeading)
                        .frame(maxHeight: .infinity, alignment: .top)
                        .background(AirlockTheme.trayBg)
                    Rectangle()
                        .fill(AirlockTheme.panelStroke)
                        .frame(width: 0.5)
                    form
                        .padding(30)
                        .frame(maxWidth: .infinity)
                }
                .fixedSize(horizontal: false, vertical: true)
            } else {
                VStack(alignment: .leading, spacing: 22) {
                    intro(titleSize: 20)
                    form
                }
                .padding(26)
            }
        }
        .frame(width: width)
        .background(AirlockTheme.surface)
        .clipShape(shape)
        .overlay(shape.strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5))
        .shadow(color: AirlockTheme.cardShadow, radius: 18, y: 6)
    }

    private func intro(titleSize: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            MascotEmblem(size: 28, pulsing: model.isBusy)

            Text("Activate tokenmaxx")
                .font(.system(size: titleSize, weight: .semibold))
                .tracking(-0.4)
                .foregroundStyle(AirlockTheme.ink)
                .padding(.top, 18)

            Text("Paste the license key you got after buying to unlock this Mac.")
                .airlockType(.body, color: AirlockTheme.muted)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 5)
        }
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("License key")
                .airlockType(.cardTitle)
                .padding(.bottom, 8)

            keyField

            if let error = model.errorMessage {
                Label(error, systemImage: "exclamationmark.circle.fill")
                    .airlockType(.detail, color: AirlockTheme.danger)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 8)
            }

            Button { model.activate() } label: {
                HStack(spacing: 6) {
                    if model.isBusy { ProgressView().controlSize(.mini) }
                    Text("Activate")
                }
            }
            .buttonStyle(BeveledPrimaryButtonStyle(controlHeight: 32, fullWidth: true))
            .keyboardShortcut(.defaultAction)
            .disabled(!canActivate)
            .padding(.top, 14)

            Link("Lost your key?", destination: URL(string: "https://api.tokenmaxx.pro/api/portal")!)
                .airlockType(.detail, color: AirlockTheme.muted)
                .padding(.top, 14)
        }
    }

    private var keyField: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        return TextField("TMX-XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX", text: $model.keyInput)
            .textFieldStyle(.plain)
            .font(.system(size: 12, design: .monospaced))
            .foregroundStyle(AirlockTheme.ink)
            .focused($keyFocused)
            .padding(.horizontal, 11)
            .frame(height: 34)
            .background(shape.fill(AirlockTheme.recessedBg))
            .overlay(
                shape.strokeBorder(
                    keyFocused ? AirlockTheme.focusRing : AirlockTheme.border,
                    lineWidth: keyFocused ? 1 : 0.5
                )
            )
            .onAppear { keyFocused = true }
    }
}

@MainActor
final class LicenseModel: ObservableObject {
    static let shared = LicenseModel()
    @Published var keyInput = ""
    @Published var errorMessage: String?
    @Published var isBusy = false
    @Published private(set) var isUnlocked = LicenseStore.isUnlocked()
    private var expiryTask: Task<Void, Never>?

    private init() {
        scheduleExpiry()
        Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(4 * 60 * 60))
                self?.refresh()
            }
        }
    }

    func refresh() {
        isUnlocked = LicenseStore.isUnlocked()
        // The engine's token file is derived from the Keychain record, and only the app
        // writes it. Restore it from a record that is valid locally, so the engine does
        // not have to wait for the validation below.
        if isUnlocked, let record = LicenseStore.read() {
            LicenseStore.syncEngineToken(record, to: LicenseStore.engineTokenFileURL)
        }
        scheduleExpiry()
        guard let key = LicenseStore.readKey(), !key.isEmpty else { return }
        keyInput = key
        Task { await post(path: "/api/license/validate", key: key) }
    }

    private func scheduleExpiry() {
        expiryTask?.cancel()
        guard let token = LicenseStore.read()?.token, let until = LicenseStore.expiry(in: token) else { return }
        let delay = until - Date().timeIntervalSince1970
        if delay <= 0 {
            isUnlocked = false
            return
        }
        expiryTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled else { return }
            self?.refresh()
        }
    }

    func activate() {
        let key = keyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        Task { await post(path: "/api/license/activate", key: key) }
    }

    func deactivate() {
        guard let record = LicenseStore.read(), !record.key.isEmpty else { return }
        Task { await post(path: "/api/license/deactivate", key: record.key) }
    }

    func handle(url: URL) {
        guard url.scheme == "airlock", url.host == "activate" else { return }
        let parts = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
        if let key = parts?.first(where: { $0.name == "key" })?.value {
            keyInput = key
            activate()
        }
    }

    /// The body that activate, validate and deactivate share.
    static func requestBody(key: String, deviceId: String, activationId: String?, hardwareId: String) -> [String: String] {
        [
            "key": key,
            "device_id": deviceId,
            "activation_id": activationId ?? "",
            "hardware_id": hardwareId
        ]
    }

    private func post(path: String, key: String) async {
        isBusy = true
        defer { isBusy = false }
        var request = URLRequest(url: URL(string: "\(LicenseStore.apiBase)\(path)")!)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        // The hardware id is read from this Mac on every request. A Keychain record
        // copied from another Mac carries that Mac's value, and sending it would
        // defeat the binding.
        guard let hardware = HardwareId.current() else {
            errorMessage = "tokenmaxx could not identify this Mac, so it cannot check the license."
            isUnlocked = LicenseStore.isUnlocked()
            return
        }
        let device = LicenseStore.deviceId()
        let body = Self.requestBody(
            key: key,
            deviceId: device,
            activationId: LicenseStore.read()?.activationId,
            hardwareId: hardware
        )
        request.httpBody = try? JSONSerialization.data(withJSONObject: body)
        do {
            let (data, response) = try await URLSession.shared.data(for: request)
            if path == "/api/license/validate", LicenseStore.readKey() != key { return }
            let http = response as? HTTPURLResponse
            guard let json = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                errorMessage = "License server did not respond."
                return
            }
            if http?.statusCode == 409, (json["error"] as? String) == "activation_missing", path == "/api/license/validate" {
                await post(path: "/api/license/activate", key: key)
                return
            }
            if let status = http?.statusCode, status == 429 || status >= 500 {
                errorMessage = status == 503
                    ? "License signing is not configured yet."
                    : ((json["error"] as? String) ?? "License server is temporarily unavailable.")
                isUnlocked = LicenseStore.isUnlocked()
                return
            }
            if http?.statusCode != 200 {
                errorMessage = (json["error"] as? String) ?? "License was rejected."
                if let statusCode = http?.statusCode,
                   (path == "/api/license/validate" || (path == "/api/license/activate" && LicenseStore.readKey() == key)),
                   (400..<500).contains(statusCode),
                   statusCode != 429 {
                    LicenseStore.clearKey()
                    isUnlocked = false
                    Updates.shared.refreshLicenseHeaders()
                }
                return
            }
            if path.hasSuffix("deactivate") {
                LicenseStore.clearKey()
                isUnlocked = false
                errorMessage = nil
                Updates.shared.refreshLicenseHeaders()
                return
            }
            guard let token = json["token"] as? String, let signature = json["signature"] as? String,
                  LicenseStore.verify(token: token, signature: signature) else {
                errorMessage = "The license token could not be verified."
                isUnlocked = false
                return
            }
            LicenseStore.save(LicenseRecord(
                key: key,
                deviceId: device,
                activationId: json["activation_id"] as? String,
                token: token,
                signature: signature,
                validUntil: json["valid_until"] as? Int,
                hardwareId: hardware,
                binding: json["binding"] as? String,
                bindingSignature: json["binding_signature"] as? String
            ))
            isUnlocked = LicenseStore.isUnlocked()
            scheduleExpiry()
            errorMessage = nil
            Updates.shared.refreshLicenseHeaders()
            Updates.shared.start()
        } catch {
            if LicenseStore.isUnlocked() {
                isUnlocked = true
            } else {
                errorMessage = "Could not reach the license server."
                isUnlocked = false
            }
        }
    }
}
