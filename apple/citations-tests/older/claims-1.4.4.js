// The decisions code of Check Citations as Lunta 1.4.4 shipped it (apple/citations/common.js at
// release-1.4.4, lines 33–40 and 1293–1406, copied verbatim): an older build, to test that it leaves
// what a newer one keeps (luntaClaims2) alone. Not used by the app.
var OlderClaims = (function () {
  var customStorage = null;
  function storage() { if (customStorage) return customStorage; try { return window.localStorage; } catch (e) { return null; } }
  function unique(list) {
    var seen = {}, out = [];
    (list || []).forEach(function (x) {
      x = String(x == null ? '' : x).trim();
      if (x && !seen.hasOwnProperty(x)) { seen[x] = true; out.push(x); }
    });
    return out;
  }
  // ---- decisions about citations (Looks right, Dismiss) ----
  // Kept under a keyed digest of the papers and the sentence checked (HMAC-SHA-256 with a random
  // key of this browser's or add-in's own), never the sentence itself: a manuscript's sentences
  // stay out of the storage. Forgotten at Disconnect (forgetClaims).

  function sha256(bytes) {
    var K = [0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
      0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
      0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
      0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
      0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
      0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
    var H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    var n = bytes.length, total = ((n + 9 + 63) >> 6) << 6, m = new Array(total), i, j;
    for (i = 0; i < total; i++) m[i] = i < n ? bytes[i] : 0;
    m[n] = 0x80;
    var bits = n * 8;
    for (i = 0; i < 8; i++) { m[total - 1 - i] = bits & 0xff; bits = Math.floor(bits / 256); }
    var w = new Array(64);
    for (var off = 0; off < total; off += 64) {
      for (i = 0; i < 16; i++) w[i] = (m[off + 4 * i] << 24) | (m[off + 4 * i + 1] << 16) | (m[off + 4 * i + 2] << 8) | m[off + 4 * i + 3];
      for (i = 16; i < 64; i++) {
        var x = w[i - 15], y = w[i - 2];
        var s0 = ((x >>> 7) | (x << 25)) ^ ((x >>> 18) | (x << 14)) ^ (x >>> 3);
        var s1 = ((y >>> 17) | (y << 15)) ^ ((y >>> 19) | (y << 13)) ^ (y >>> 10);
        w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
      }
      var a = H[0], b = H[1], c = H[2], d = H[3], e = H[4], f = H[5], g = H[6], h = H[7];
      for (i = 0; i < 64; i++) {
        var S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
        var t1 = (h + S1 + ((e & f) ^ (~e & g)) + K[i] + w[i]) | 0;
        var S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
        var t2 = (S0 + ((a & b) ^ (a & c) ^ (b & c))) | 0;
        h = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0;
      }
      H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
      H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
    }
    var out = [];
    for (i = 0; i < 8; i++) for (j = 3; j >= 0; j--) out.push((H[i] >>> (8 * j)) & 0xff);
    return out;
  }
  function utf8Bytes(s) {
    var t = unescape(encodeURIComponent(String(s))), out = new Array(t.length);
    for (var i = 0; i < t.length; i++) out[i] = t.charCodeAt(i);
    return out;
  }
  function hexOf(bytes) { return bytes.map(function (b) { return (b < 16 ? '0' : '') + b.toString(16); }).join(''); }
  /** HMAC-SHA-256 of a text under a key (both UTF-8), as hex. */
  function hmacSha256Hex(key, text) {
    var k = utf8Bytes(key);
    if (k.length > 64) k = sha256(k);
    var inner = [], outer = [];
    for (var i = 0; i < 64; i++) { var b = k[i] || 0; inner.push(b ^ 0x36); outer.push(b ^ 0x5c); }
    return hexOf(sha256(outer.concat(sha256(inner.concat(utf8Bytes(text))))));
  }

  var claimSecretInMemory = null;
  function randomHex(n) {
    var a = [], c = (typeof crypto !== 'undefined' && crypto.getRandomValues) ? crypto : null;
    if (c) { var u = new Uint8Array(n); c.getRandomValues(u); for (var i = 0; i < n; i++) a.push(u[i]); }
    else for (var j = 0; j < n; j++) a.push(Math.floor(Math.random() * 256));
    return hexOf(a);
  }
  /** This browser's (add-in's) key for the digests, made the first time. */
  function claimSecret() {
    var s = storage(), k = null;
    try { k = s && s.getItem('luntaClaimsKey'); } catch (e) { k = null; }
    if (/^[0-9a-f]{64}$/.test(k || '')) return k;
    if (!s) return claimSecretInMemory || (claimSecretInMemory = randomHex(32));
    k = randomHex(32);
    try { s.setItem('luntaClaimsKey', k); } catch (e) { return claimSecretInMemory || (claimSecretInMemory = k); }
    return k;
  }
  function plainClaimKey(ids, claim) { return unique(ids).join(',') + '|' + String(claim || '').replace(/\s+/g, ' ').trim(); }
  function digestOf(plain) { return 'h1:' + hmacSha256Hex(claimSecret(), plain).slice(0, 32); }
  /** Where a decision about a citation is remembered: a keyed digest of its papers and the sentence checked. */
  function claimKey(ids, claim) { return digestOf(plainClaimKey(ids, claim)); }

  function saveClaims(all) { try { storage().setItem('luntaClaims', JSON.stringify(all)); } catch (e) {} }
  function claimDecisions() {
    var all;
    try { all = JSON.parse((storage() && storage().getItem('luntaClaims')) || '{}') || {}; } catch (e) { return {}; }
    // an earlier version kept "ids|sentence": the same decisions under their digests, the sentences gone
    var keys = Object.keys(all), old = keys.filter(function (k) { return k.indexOf('h1:') !== 0; });
    if (!old.length) return all;
    var out = {};
    keys.forEach(function (k) {
      if (k.indexOf('h1:') === 0) { out[k] = all[k]; return; }
      var bar = k.indexOf('|');
      if (bar < 0 || (all[k] !== 'right' && all[k] !== 'dismissed')) return;
      out[digestOf(plainClaimKey(k.slice(0, bar).split(','), k.slice(bar + 1)))] = all[k];
    });
    saveClaims(out);
    return out;
  }
  /** Remembers "right" (Looks right), "dismissed", or nothing (null). At most 2,000 kept. */
  function rememberClaim(key, state) {
    var all = claimDecisions();
    if (state) all[key] = state; else delete all[key];
    var keys = Object.keys(all);
    if (keys.length > 2000) keys.slice(0, keys.length - 2000).forEach(function (k) { delete all[k]; });
    saveClaims(all);
    return all;
  }
  /** Forgets every decision and the key (Disconnect). */
  function forgetClaims() {
    var s = storage();
    claimSecretInMemory = null;
    if (!s) return;
    ['luntaClaims', 'luntaClaimsKey'].forEach(function (k) {
      try { if (s.removeItem) s.removeItem(k); else s.setItem(k, ''); } catch (e) {}
    });
  }
  return { useStorage: function (s) { customStorage = s || null; claimSecretInMemory = null; }, claimKey: claimKey, claimDecisions: claimDecisions, rememberClaim: rememberClaim, forgetClaims: forgetClaims };
})();
module.exports = OlderClaims;
