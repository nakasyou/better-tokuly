import { describe, expect, it } from "vitest";
import { captureProblem, DEFAULT_DEVICE, deviceOptions } from "./capture";

const device = (kind: MediaDeviceKind, deviceId: string, label = "") =>
  ({ kind, deviceId, label, groupId: "", toJSON: () => ({}) }) as MediaDeviceInfo;

describe("captureProblem", () => {
  it("names a refusal, a missing device and anything else", () => {
    const named = (name: string) => Object.assign(new Error(name), { name });
    expect(captureProblem(named("NotAllowedError"))).toBe("denied");
    expect(captureProblem(named("NotFoundError"))).toBe("noDevice");
    expect(captureProblem(named("OverconstrainedError"))).toBe("noDevice");
    expect(captureProblem(named("NotReadableError"))).toBe("captureFailed");
    expect(captureProblem("?")).toBe("captureFailed");
  });
});

describe("deviceOptions", () => {
  it("puts the system's choice first and numbers the devices it may not name yet", () => {
    const devices = [
      device("videoinput", "default"),
      device("videoinput", "cam-1", "FaceTime HD"),
      device("videoinput", "cam-2"),
      device("audioinput", "mic-1", "USB Mic"),
    ];
    expect(deviceOptions(devices, "videoinput", "カメラ")).toEqual([
      { value: DEFAULT_DEVICE, label: "カメラ" },
      { value: "cam-1", label: "FaceTime HD" },
      { value: "cam-2", label: "カメラ 2" },
    ]);
    expect(deviceOptions(devices, "audioinput", "マイク")).toEqual([
      { value: DEFAULT_DEVICE, label: "マイク" },
      { value: "mic-1", label: "USB Mic" },
    ]);
  });
});
