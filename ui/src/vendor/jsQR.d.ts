// jsQR 1.4.0 (Apache-2.0, vendored: ./jsQR.js and ./jsQR.LICENSE). No CDN.
export interface QRCode { data: string }
declare function jsQR(data: Uint8ClampedArray, width: number, height: number, options?: { inversionAttempts?: 'dontInvert' | 'onlyInvert' | 'attemptBoth' | 'invertFirst' }): QRCode | null
export default jsQR
