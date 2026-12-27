import Foundation

/// Open through my library: the university library's proxy link (EZproxy, OpenAthens and the like,
/// from the library's "off-campus access" page), set once. A paper with no PDF then offers "Open
/// with Library Access": the journal's page through that link, in the browser, where the user signs
/// in as they would by hand and downloads the PDF to bring into Lunta.
///
/// The link stays on this device (UserDefaults), and the paper's address goes only to the library
/// the user named, in their browser: Lunta itself sends nothing.
///
/// The forms libraries give, and what is put in them:
///   https://login.ezproxy.uni.edu/login?url=                    + the address, percent-encoded
///   https://go.openathens.net/redirector/uni.edu?url=            + the address, percent-encoded
///   https://proxy.uni.edu/login?qurl={url}                      {url} replaced by it, percent-encoded
///   anything else that ends without "=" or {url}                + the address as it is
enum LibraryAccess {
    static let key = "libraryAccessLink"

    static var stored: String { UserDefaults.standard.string(forKey: key) ?? "" }

    /// The link as typed is usable: an absolute https (or http) address with a host.
    static func valid(_ link: String) -> Bool {
        let t = link.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "{url}", with: "x")
        guard let u = URL(string: t), let s = u.scheme?.lowercased(), s == "https" || s == "http" else { return false }
        return !(u.host ?? "").isEmpty
    }

    /// The paper's own page: doi.org for a DOI, else its link (http and https only).
    static func target(doi: String, url: String) -> String? {
        let d = doi.trimmingCharacters(in: .whitespacesAndNewlines)
        if !d.isEmpty {
            let path = d.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed.subtracting(CharacterSet(charactersIn: "?#"))) ?? d
            return "https://doi.org/" + path
        }
        let u = url.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parsed = URL(string: u), let s = parsed.scheme?.lowercased(), s == "https" || s == "http", !(parsed.host ?? "").isEmpty else { return nil }
        return u
    }

    /// The address through the library: nil without a usable link or a page to open.
    static func link(_ link: String, doi: String, url: String) -> URL? {
        let p = link.trimmingCharacters(in: .whitespacesAndNewlines)
        guard valid(p), let t = target(doi: doi, url: url) else { return nil }
        let encoded = t.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-._~"))) ?? t
        let s: String
        if p.contains("{url}") { s = p.replacingOccurrences(of: "{url}", with: encoded) }
        else if p.hasSuffix("=") { s = p + encoded }
        else { s = p + t }
        return URL(string: s)
    }
}
