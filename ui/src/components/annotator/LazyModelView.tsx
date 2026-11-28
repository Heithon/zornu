import { lazy, Suspense, type ComponentProps } from "react";

const Impl = lazy(() => import("./ModelView").then((m) => ({ default: m.ModelView })));

/** Three.js 与 BVH 拾取按需加载，首屏只下载工作台外壳。 */
export function ModelView(props: ComponentProps<typeof Impl>) {
  return (
    <Suspense fallback={props.fallback}>
      <Impl {...props} />
    </Suspense>
  );
}
