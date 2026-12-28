/// <reference types="wxt/client" />

declare function defineBackground(
  main: () => void,
): import("wxt/dist/types").BackgroundDefinition;
declare function defineBackground(
  definition: import("wxt/dist/types").BackgroundDefinition,
): import("wxt/dist/types").BackgroundDefinition;

declare function defineContentScript(
  definition: import("wxt/dist/types").ContentScriptDefinition,
): import("wxt/dist/types").ContentScriptDefinition;
