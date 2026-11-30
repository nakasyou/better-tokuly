import {
  type CaptureProblem,
  type CaptureSource,
  canCaptureScreen,
  canPublish,
  captureProblem,
  DEFAULT_DEVICE,
  deviceOptions,
  type MediaSession,
  MediaSessionError,
  openCapture,
  publishOverWhip,
} from "@tokuly/webrtc";
import { Camera, Mic, MicOff, MonitorUp, Radio, Square, VideoOff } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { Button } from "#/components/button";
import { streamClient } from "#/lib/api";
import { cn } from "#/lib/cn";
import { errorMessage } from "#/lib/errors";
import { SelectInput } from "../overlays/fields";

type Phase = "idle" | "connecting" | "publishing";

/**
 * Going live from the studio itself, without OBS: pick the camera or a
 * screen and the microphone, check the preview, send. The picture and
 * sound go to the media server over WebRTC (WHIP) with the stream key,
 * which is read when sending starts and kept nowhere (`@tokuly/webrtc`).
 */
export function PublishPanel({
  streamId,
  onPublishingChange,
}: {
  streamId: string;
  onPublishingChange(publishing: boolean): void;
}) {
  const { t } = useTranslation("live");
  const studio = useTranslation("studio").t;
  const preview = useRef<HTMLVideoElement>(null);
  const [source, setSource] = useState<CaptureSource>("camera");
  const [cameraId, setCameraId] = useState(DEFAULT_DEVICE);
  const [microphoneId, setMicrophoneId] = useState(DEFAULT_DEVICE);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [media, setMedia] = useState<MediaStream | null>(null);
  const [problem, setProblem] = useState<CaptureProblem | "">("");
  const [micMuted, setMicMuted] = useState(false);
  const [phase, setPhase] = useState<Phase>("idle");
  const session = useRef<MediaSession | null>(null);
  const abort = useRef<AbortController | null>(null);
  const notify = useRef(onPublishingChange);
  useEffect(() => {
    notify.current = onPublishingChange;
  });
  const supported = canPublish();

  // The capture follows the chosen source and devices, and nothing else: opening it again stops
  // the tracks a running broadcast sends. A screen is asked for with a click (the engine demands
  // a gesture), the camera as soon as the panel opens.
  const [screenAsked, setScreenAsked] = useState(0);
  useEffect(() => {
    if (!supported) return;
    if (source === "screen" && screenAsked === 0) return;
    let cancelled = false;
    let opened: MediaStream | null = null;
    openCapture(source, cameraId, microphoneId)
      .then(async (stream) => {
        if (cancelled) {
          for (const track of stream.getTracks()) track.stop();
          return;
        }
        opened = stream;
        setMedia(stream);
        setProblem("");
        // Device names are only readable once access was granted.
        setDevices(await navigator.mediaDevices.enumerateDevices());
      })
      .catch((error: unknown) => {
        if (cancelled) return;
        setMedia(null);
        setProblem(captureProblem(error));
        if (source === "screen") setScreenAsked(0);
      });
    return () => {
      cancelled = true;
      if (opened) for (const track of opened.getTracks()) track.stop();
    };
  }, [supported, source, cameraId, microphoneId, screenAsked]);

  useEffect(() => {
    if (preview.current) preview.current.srcObject = media;
  }, [media]);

  useEffect(() => {
    if (media) for (const track of media.getAudioTracks()) track.enabled = !micMuted;
  }, [media, micMuted]);

  const stop = () => {
    abort.current?.abort();
    abort.current = null;
    session.current?.close();
    session.current = null;
    setPhase("idle");
    notify.current(false);
  };
  // Leaving the stream (another one picked, the app closed) stops sending.
  useEffect(
    () => () => {
      abort.current?.abort();
      session.current?.close();
    },
    [],
  );
  // The capture ended (the shared screen was closed): so does the broadcast from here.
  useEffect(() => {
    if (!media && session.current) stop();
  }, [media]);

  const start = async () => {
    if (!media) return;
    const controller = new AbortController();
    abort.current = controller;
    setPhase("connecting");
    try {
      // The key is asked for at the moment it is needed and handed straight to the handshake.
      const { ingest } = await streamClient().getIngestInfo({ streamId });
      if (!ingest) throw new MediaSessionError(0);
      const opened = await publishOverWhip(
        ingest.whipUrl,
        ingest.whipBearerToken,
        media,
        controller.signal,
      );
      if (controller.signal.aborted) return opened.close();
      session.current = opened;
      setPhase("publishing");
      notify.current(true);
      opened.connection.addEventListener("connectionstatechange", () => {
        const state = opened.connection.connectionState;
        if (session.current !== opened) return;
        if (state === "failed" || state === "closed") {
          toast.error(t("publish.lost"));
          stop();
        }
      });
    } catch (error) {
      if (controller.signal.aborted) return;
      setPhase("idle");
      toast.error(
        error instanceof MediaSessionError
          ? t(error.status === 0 ? "publish.unreachable" : "publish.refused")
          : errorMessage(error),
      );
    }
  };

  if (!supported)
    return (
      <p className="rounded-2xl bg-surface-2 px-4 py-3 text-sm font-bold text-ink-soft">
        {studio("publish.unsupported")}
      </p>
    );

  const busy = phase !== "idle";
  const problemText = (kind: CaptureProblem) =>
    // The desktop asks the system, not a browser, for the camera and microphone.
    kind === "denied" ? studio("publish.denied") : t(`publish.${kind}`);
  const sources: { value: CaptureSource; label: string }[] = [
    { value: "camera", label: t("publish.camera") },
    ...(canCaptureScreen() ? [{ value: "screen" as const, label: t("publish.screen") }] : []),
  ];

  return (
    <div className="flex flex-col gap-4" data-testid="publish-panel" data-phase={phase}>
      {sources.length > 1 && (
        <div className="flex gap-2">
          {sources.map((option) => (
            <button
              key={option.value}
              type="button"
              aria-pressed={source === option.value}
              onClick={() => {
                if (busy) return void toast.message(t("publish.stopFirst"));
                setMedia(null);
                setScreenAsked(0);
                setSource(option.value);
              }}
              className={cn(
                "h-9 rounded-full border-2 px-3.5 text-sm font-black",
                source === option.value
                  ? "border-ink bg-sun text-[#17122b]"
                  : "border-line text-ink-soft hover:text-ink",
              )}
            >
              {option.label}
            </button>
          ))}
        </div>
      )}
      <div className="relative aspect-video w-full overflow-hidden rounded-2xl bg-black">
        <video
          ref={preview}
          className={cn("size-full object-contain", source === "camera" && "-scale-x-100")}
          autoPlay
          playsInline
          muted
          data-testid="publish-preview"
        />
        {!media && (
          <div className="absolute inset-0 grid place-items-center p-4 text-center text-white">
            {source === "screen" && !problem ? (
              <Button
                variant="secondary"
                icon={<MonitorUp />}
                onClick={() => setScreenAsked((value) => value + 1)}
              >
                {t("publish.chooseScreen")}
              </Button>
            ) : (
              <div className="flex max-w-xs flex-col items-center gap-2">
                <VideoOff className="size-8" />
                <p className="text-sm font-bold">
                  {problem ? problemText(problem) : t("publish.opening")}
                </p>
                {source === "screen" && (
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => setScreenAsked((value) => value + 1)}
                  >
                    {t("publish.chooseScreen")}
                  </Button>
                )}
              </div>
            )}
          </div>
        )}
        {phase === "publishing" && (
          <span className="absolute top-2 left-2 flex h-6 items-center gap-1 rounded-md bg-live px-1.5 text-[11px] font-black text-white">
            <Radio className="size-3.5" />
            {t("publish.sending")}
          </span>
        )}
      </div>
      <div className="grid grid-cols-2 gap-3">
        {source === "camera" && (
          <SelectInput
            label={t("publish.cameraDevice")}
            value={cameraId}
            disabled={busy}
            onChange={setCameraId}
            options={deviceOptions(devices, "videoinput", t("publish.defaultCamera"))}
          />
        )}
        <SelectInput
          label={t("publish.microphone")}
          value={microphoneId}
          disabled={busy}
          onChange={setMicrophoneId}
          options={deviceOptions(devices, "audioinput", t("publish.defaultMicrophone"))}
        />
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {phase === "publishing" ? (
          <Button variant="danger" icon={<Square className="fill-current" />} onClick={stop}>
            {t("publish.stop")}
          </Button>
        ) : (
          <Button
            loading={phase === "connecting"}
            disabled={!media}
            icon={source === "camera" ? <Camera /> : <MonitorUp />}
            onClick={() => void start()}
          >
            {t("publish.start")}
          </Button>
        )}
        <Button
          variant="secondary"
          aria-pressed={micMuted}
          disabled={!media}
          icon={micMuted ? <MicOff /> : <Mic />}
          onClick={() => setMicMuted(!micMuted)}
        >
          {t(micMuted ? "publish.unmuteMic" : "publish.muteMic")}
        </Button>
      </div>
      <p className="text-xs leading-relaxed text-ink-faint">{studio("publish.keepOpen")}</p>
    </div>
  );
}
