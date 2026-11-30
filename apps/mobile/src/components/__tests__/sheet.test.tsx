import { fireEvent, render, screen } from "@testing-library/react-native";
import { useState } from "react";
import { Text, TextInput, View } from "react-native";
import { Sheet, SheetHost } from "../sheet";

// The real portal: what this checks is how its host keeps each sheet apart.
jest.unmock("@rn-primitives/portal");

function Typed() {
  const [value, setValue] = useState("");
  return <TextInput testID="typed" value={value} onChangeText={setValue} />;
}

/** A list: a row with a closed sheet, then a row whose sheet is open and being typed in. */
function List({ firstRow }: { firstRow: boolean }) {
  return (
    <View>
      {firstRow && (
        <Sheet visible={false} onClose={() => {}}>
          <Text>closed</Text>
        </Sheet>
      )}
      <Sheet visible onClose={() => {}}>
        <Typed />
      </Sheet>
    </View>
  );
}

describe("Sheet", () => {
  it("keeps what an open sheet holds when a row before it goes", async () => {
    const app = (firstRow: boolean) => (
      <>
        <List firstRow={firstRow} />
        <SheetHost />
      </>
    );
    const { rerender } = await render(app(true));
    await fireEvent.changeText(screen.getByTestId("typed"), "favorites");
    // The first row leaves the list (scrolled out of its window, or the data changed).
    await rerender(app(false));
    expect(screen.getByTestId("typed").props.value).toBe("favorites");
  });
});
