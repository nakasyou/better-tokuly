import BottomSheet from "@expo/ui/community/bottom-sheet";
import { Portal, PortalHost } from "@rn-primitives/portal";
import { type ReactNode, useContext, useEffect, useId, useRef, useState } from "react";
import { Keyboard, useWindowDimensions, View } from "react-native";

import { AccountThemes, StageTheme, useTheme } from "#/lib/theme";

/** Where every `Sheet` is drawn: once, in the root layout, inside the app's providers. */
export const SheetHost = PortalHost;

/**
 * A sheet rising from the bottom, drawn by the platform (Jetpack Compose's
 * `ModalBottomSheet`, SwiftUI's sheet) through `@expo/ui`: it can be dragged
 * down, closes on the back button and a tap outside, and fits its content
 * up to most of the space above the keyboard (a `ScrollView` inside scrolls
 * the rest). `onClose` is called when the person closes it, not when
 * `visible` turns false.
 *
 * It is drawn at `SheetHost`, not where it is written: a sheet opened from a
 * list row would otherwise sit inside that list's `ScrollView`, which takes
 * the first tap while the keyboard is open to close it (#975), and goes when
 * the row is recycled. The colours of the place it was opened from come
 * along.
 */
export function Sheet(props: SheetProps) {
  const name = useId();
  const themes = useContext(AccountThemes);
  const stage = useContext(StageTheme);
  // The host draws every sheet in one list, and keys none of them: this key keeps each sheet
  // itself (and what is typed in it) when one before it goes, as a row leaving a list does.
  return (
    <Portal name={`sheet${name}`}>
      <AccountThemes.Provider key={name} value={themes}>
        <StageTheme.Provider value={stage}>
          <SheetBody {...props} />
        </StageTheme.Provider>
      </AccountThemes.Provider>
    </Portal>
  );
}

interface SheetProps {
  visible: boolean;
  onClose(): void;
  /** False while the person may not close it (an answer is on its way): no drag, back or tap outside. */
  dismissible?: boolean;
  testID?: string;
  children: ReactNode;
}

function SheetBody({ visible, onClose, dismissible = true, testID, children }: SheetProps) {
  const theme = useTheme();
  const { height } = useWindowDimensions();
  const keyboard = useKeyboardHeight();
  // The sheet also reports closing when `visible` is taken away.
  const shown = useRef(visible);
  shown.current = visible;
  return (
    <BottomSheet
      index={visible ? 0 : -1}
      enablePanDownToClose={dismissible}
      onClose={() => shown.current && onClose()}
      backgroundStyle={{ backgroundColor: theme.colors.surface }}
    >
      <View
        testID={testID}
        className="bg-surface px-2 pb-3"
        style={[theme.variables, { maxHeight: (height - keyboard) * 0.85 }]}
      >
        {children}
      </View>
    </BottomSheet>
  );
}

/** How much of the window the soft keyboard covers (0 while it is closed). */
function useKeyboardHeight(): number {
  const [height, setHeight] = useState(() => Keyboard.metrics()?.height ?? 0);
  useEffect(() => {
    const shown = Keyboard.addListener("keyboardDidShow", (event) =>
      setHeight(event.endCoordinates.height),
    );
    const hidden = Keyboard.addListener("keyboardDidHide", () => setHeight(0));
    return () => {
      shown.remove();
      hidden.remove();
    };
  }, []);
  return height;
}
