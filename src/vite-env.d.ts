/// <reference types="svelte" />
/// <reference types="vite/client" />
declare module "*.po?raw" {
  const text: string;
  export default text;
}
