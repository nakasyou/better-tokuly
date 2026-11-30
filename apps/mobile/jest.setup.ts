// Device modules the screens touch, mocked at the edge.
jest.mock("expo-secure-store", () => {
  const store = new Map<string, string>();
  return {
    AFTER_FIRST_UNLOCK_THIS_DEVICE_ONLY: 0,
    getItem: jest.fn((key: string) => store.get(key) ?? null),
    getItemAsync: jest.fn(async (key: string) => store.get(key) ?? null),
    setItemAsync: jest.fn(async (key: string, value: string) => void store.set(key, value)),
    deleteItemAsync: jest.fn(async (key: string) => void store.delete(key)),
  };
});

// A Japanese phone: the app's first language.
jest.mock("expo-localization", () => ({
  getLocales: () => [{ languageTag: "ja-JP" }],
  getCalendars: () => [{ timeZone: "Asia/Tokyo" }],
}));

// LiveKit's native side (WebRTC, the system's audio session) of rooms and hangouts.
jest.mock("@livekit/react-native", () => ({
  registerGlobals: jest.fn(),
  AndroidAudioTypePresets: { communication: {}, media: {} },
  AudioSession: {
    configureAudio: jest.fn(async () => {}),
    startAudioSession: jest.fn(async () => {}),
    stopAudioSession: jest.fn(async () => {}),
  },
}));

// The phone's network state: online, and nothing changes unless a test says so.
jest.mock("expo-network", () => ({
  addNetworkStateListener: jest.fn(() => ({ remove: jest.fn() })),
}));

// The segmented control's native side (UISegmentedControl): tests render the package's own
// JavaScript control, the one Android uses, whose segments carry their test IDs.
jest.mock("@react-native-segmented-control/segmented-control", () =>
  jest.requireActual("@react-native-segmented-control/segmented-control/js/SegmentedControl.js"),
);

// The native bottom sheet (`@expo/ui`, Compose / SwiftUI): tests see its content while it is
// open, and "sheet-outside" stands for a tap outside it (closes it when it may be closed).
jest.mock("@expo/ui/community/bottom-sheet", () => {
  const { createElement, Fragment } = jest.requireActual("react");
  const { Pressable } = jest.requireActual("react-native");
  return {
    __esModule: true,
    default: ({
      index,
      enablePanDownToClose,
      onClose,
      children,
    }: {
      index?: number;
      enablePanDownToClose?: boolean;
      onClose?(): void;
      children: unknown;
    }) =>
      index === -1
        ? null
        : createElement(
            Fragment,
            null,
            createElement(Pressable, {
              testID: "sheet-outside",
              onPress: enablePanDownToClose ? onClose : undefined,
            }),
            children,
          ),
  };
});

// Sheets go to a portal host in the root layout; tests render them where they are written.
jest.mock("@rn-primitives/portal", () => ({
  Portal: ({ children }: { children: unknown }) => children,
  PortalHost: () => null,
}));
