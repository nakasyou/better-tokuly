import { QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { create } from "@tokuly/api";
import * as dev from "@tokuly/api/gen/tokuly/dev/v1/dev_pb.js";
import { SafeAreaProvider } from "react-native-safe-area-context";
import { api } from "#/lib/api";
import { testQueryClient } from "#/testing/query";
import { MiniAppPicker } from "../store-picker";

jest.mock("#/lib/api", () => ({ api: jest.fn(), apiWith: jest.fn(), authClient: jest.fn() }));

const app = (n: number, name: string) =>
  create(dev.MiniAppSchema, {
    appId: `0193b7a2-1c2d-7e3f-8a9b-${String(n).padStart(12, "0")}`,
    name,
    origin: "https://apps.example",
    developer: { handle: "dev" },
  });
/** Searches wait out the debounce (300 ms) for real. */
const WAIT = { timeout: 5000 };
const WARIKAN = app(1, "割り勘");
const NITTEI = app(2, "日程調整");

/** The store, at the edge: every search it was asked. */
function store(): string[] {
  const asked: string[] = [];
  const service = {
    listMiniApps: async ({ query }: { query: string }) => {
      asked.push(query);
      return {
        miniApps: [WARIKAN, NITTEI].filter((miniApp) => miniApp.name.includes(query)),
        page: {},
      };
    },
  };
  jest.mocked(api).mockReturnValue({ service: () => service } as never);
  return asked;
}

async function show(onPick = jest.fn()) {
  await render(
    <SafeAreaProvider
      initialMetrics={{
        frame: { x: 0, y: 0, width: 320, height: 640 },
        insets: { top: 0, left: 0, right: 0, bottom: 0 },
      }}
    >
      <QueryClientProvider client={testQueryClient()}>
        <MiniAppPicker visible onPick={onPick} onClose={() => {}} />
      </QueryClientProvider>
    </SafeAreaProvider>,
  );
  return onPick;
}

describe("the chat's mini app picker", () => {
  it("lists the store and narrows it as the person types", async () => {
    const asked = store();
    await show();
    await waitFor(() => expect(screen.getByText("日程調整")).toBeTruthy(), WAIT);
    expect(screen.getByText("割り勘")).toBeTruthy();
    expect(screen.getAllByText("@dev がつくったミニアプリ")).toHaveLength(2);

    fireEvent.changeText(screen.getByTestId("mini-app-search"), " 日程 ");
    // The narrowed answer, not a moment in between.
    await waitFor(() => {
      expect(screen.queryByText("割り勘")).toBeNull();
      expect(screen.getByText("日程調整")).toBeTruthy();
    }, WAIT);
    expect(asked).toEqual(["", "日程"]);
  });

  it("says when nothing matches", async () => {
    store();
    await show();
    await waitFor(() => expect(screen.getByText("日程調整")).toBeTruthy(), WAIT);
    expect(screen.getByText("割り勘")).toBeTruthy();
    fireEvent.changeText(screen.getByTestId("mini-app-search"), "ない");
    await waitFor(() => expect(screen.getByText(/見つからなかったよ/)).toBeTruthy(), WAIT);
  });

  it("hands over the mini app picked, once however fast the taps come", async () => {
    store();
    const onPick = await show();
    await waitFor(() => expect(screen.getByText("日程調整")).toBeTruthy(), WAIT);
    expect(screen.getByText("割り勘")).toBeTruthy();
    fireEvent.press(screen.getByText("割り勘"));
    fireEvent.press(screen.getByText("割り勘"));
    expect(onPick).toHaveBeenCalledTimes(1);
    expect(onPick.mock.calls[0]?.[0].appId).toBe(WARIKAN.appId);
  });
});
