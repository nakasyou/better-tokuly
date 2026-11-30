/**
 * The picture and sound a broadcast starts from: a camera, or a screen with
 * the microphone on top. Opening a capture asks for permission; what went
 * wrong is told as a key (`publish.<problem>` in the `live` strings), never
 * as the engine's own message.
 */

export type CaptureSource = "camera" | "screen";

/** The system's own choice of device. */
export const DEFAULT_DEVICE = "default";

/** Why there is no picture. */
export type CaptureProblem = "denied" | "noDevice" | "captureFailed";

/** Whether this engine can capture and publish at all. */
export function canPublish(): boolean {
  return (
    typeof navigator !== "undefined" &&
    Boolean(navigator.mediaDevices?.getUserMedia) &&
    typeof RTCPeerConnection !== "undefined"
  );
}

/** Whether this engine can capture a screen (a window or a display). */
export function canCaptureScreen(): boolean {
  return typeof navigator !== "undefined" && Boolean(navigator.mediaDevices?.getDisplayMedia);
}

/**
 * Opens a capture: the camera at 720p with the microphone, or a screen (and
 * its sound where the engine offers it) with the microphone added when the
 * screen brings none. A screen must be asked for from a user gesture.
 */
export async function openCapture(
  source: CaptureSource,
  cameraId: string,
  microphoneId: string,
): Promise<MediaStream> {
  const audio = microphoneId === DEFAULT_DEVICE ? true : { deviceId: { exact: microphoneId } };
  if (source === "camera") {
    const size = { width: { ideal: 1280 }, height: { ideal: 720 } };
    return navigator.mediaDevices.getUserMedia({
      video: cameraId === DEFAULT_DEVICE ? size : { deviceId: { exact: cameraId }, ...size },
      audio,
    });
  }
  const screen = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: true });
  if (screen.getAudioTracks().length === 0) {
    try {
      const voice = await navigator.mediaDevices.getUserMedia({ audio });
      for (const track of voice.getAudioTracks()) screen.addTrack(track);
    } catch {
      // No microphone: the screen goes out silent.
    }
  }
  return screen;
}

/** What a failed `openCapture` means for the person. */
export function captureProblem(error: unknown): CaptureProblem {
  const name = error instanceof DOMException || error instanceof Error ? error.name : "";
  if (name === "NotAllowedError") return "denied";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "noDevice";
  return "captureFailed";
}

/**
 * The devices of one kind to choose from, the system's choice first. Their
 * names are only readable once access was granted; before that each is
 * numbered after `fallback`.
 */
export function deviceOptions(
  devices: readonly MediaDeviceInfo[],
  kind: MediaDeviceKind,
  fallback: string,
): { value: string; label: string }[] {
  return [
    { value: DEFAULT_DEVICE, label: fallback },
    ...devices
      .filter(
        (device) => device.kind === kind && device.deviceId && device.deviceId !== DEFAULT_DEVICE,
      )
      .map((device, index) => ({
        value: device.deviceId,
        label: device.label || `${fallback} ${index + 1}`,
      })),
  ];
}
