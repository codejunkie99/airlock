import AppKit
import SwiftUI

struct ActivationView: View {
    @ObservedObject var model: LicenseModel

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("tokenmaxx")
                .font(.system(size: 28, weight: .semibold))
            Text("Paste your license key to unlock this Mac.")
                .foregroundStyle(.secondary)
            TextField("License key", text: $model.keyInput)
                .textFieldStyle(.roundedBorder)
                .font(.system(.body, design: .monospaced))
            if let error = model.errorMessage {
                Text(error).foregroundStyle(.red).font(.callout)
            }
            HStack {
                Button("Activate") { model.activate() }
                    .buttonStyle(.borderedProminent)
                    .disabled(model.isBusy || model.keyInput.trimmingCharacters(in: .whitespaces).isEmpty)
                Button("Buy for $3.99") { model.buy() }
                    .disabled(model.isBusy)
            }
            Link("Lost your key?", destination: URL(string: "https://api.tokenmaxx.pro/api/portal")!)
            if model.isUnlocked {
                Text("License active on this Mac.")
                Button("Deactivate") { model.deactivate() }
            }
        }
        .padding(28)
        .frame(maxWidth: 460, alignment: .leading)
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
                await self?.refresh()
            }
        }
    }

    func refresh() {
        isUnlocked = LicenseStore.isUnlocked()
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
            await self?.refresh()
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

    func buy() {
        let device = LicenseStore.deviceId()
        Task {
            isBusy = true
            defer { isBusy = false }
            var request = URLRequest(url: URL(string: "\(LicenseStore.apiBase)/api/checkout")!)
            request.httpMethod = "POST"
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: ["device_id": device])
            do {
                let (data, response) = try await URLSession.shared.data(for: request)
                guard let http = response as? HTTPURLResponse, http.statusCode < 400,
                      let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let urlString = json["url"] as? String, let url = URL(string: urlString) else {
                    errorMessage = "Checkout is not available right now."
                    return
                }
                NSWorkspace.shared.open(url)
                await pollClaim(device: device)
            } catch {
                errorMessage = "Checkout is not available right now."
            }
        }
    }

    func handle(url: URL) {
        guard url.scheme == "airlock", url.host == "activate" else { return }
        let parts = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
        if let key = parts?.first(where: { $0.name == "key" })?.value {
            keyInput = key
            activate()
        }
    }

    private func post(path: String, key: String) async {
        isBusy = true
        defer { isBusy = false }
        var request = URLRequest(url: URL(string: "\(LicenseStore.apiBase)\(path)")!)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let device = LicenseStore.deviceId()
        let body: [String: String] = [
            "key": key,
            "device_id": device,
            "activation_id": LicenseStore.read()?.activationId ?? ""
        ]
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
                validUntil: json["valid_until"] as? Int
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

    private func pollClaim(device: String) async {
        for _ in 0..<40 {
            try? await Task.sleep(for: .seconds(3))
            var request = URLRequest(url: URL(string: "\(LicenseStore.apiBase)/api/license/claim?device_id=\(device)")!)
            guard let (data, response) = try? await URLSession.shared.data(for: request),
                  let http = response as? HTTPURLResponse, http.statusCode == 200,
                  let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let key = json["key"] as? String else { continue }
            keyInput = key
            await post(path: "/api/license/activate", key: key)
            return
        }
    }
}
