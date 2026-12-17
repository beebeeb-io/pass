// A fake camera that films one QR: Chromium's fake video capture reads a y4m file at launch, so the QR (a screenshot of the
// new device's screen) is turned into a short y4m with ffmpeg first. Local e2e only.
import { execFileSync } from 'node:child_process'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

export function fakeCameraArgs(png: Buffer): { args: string[]; dir: string } {
  const dir = mkdtempSync(join(tmpdir(), 'pass-cam-'))
  writeFileSync(join(dir, 'qr.png'), png)
  // white margin around the code (a QR needs a quiet zone), 640x480, 10 fps, 2 s looped by Chromium
  execFileSync('ffmpeg', ['-y', '-loglevel', 'error', '-loop', '1', '-i', join(dir, 'qr.png'), '-vf',
    'scale=-2:380:flags=neighbor,pad=640:480:(ow-iw)/2:(oh-ih)/2:white', '-t', '2', '-r', '10', '-pix_fmt', 'yuv420p', join(dir, 'cam.y4m')])
  return { dir, args: ['--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream', `--use-file-for-fake-video-capture=${join(dir, 'cam.y4m')}`] }
}
