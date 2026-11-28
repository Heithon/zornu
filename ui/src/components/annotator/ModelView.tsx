import { Bounds, Html, OrbitControls } from "@react-three/drei";
import { Canvas, useLoader, type ThreeEvent } from "@react-three/fiber";
import { Component, Suspense, useEffect, useRef, type ComponentRef, type ReactNode, type RefObject } from "react";
import * as THREE from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { acceleratedRaycast, computeBoundsTree, disposeBoundsTree } from "three-mesh-bvh";

/* BVH 空间加速树：高面数 .glb 表面射线求交保持亚毫秒级。 */
THREE.Mesh.prototype.raycast = acceleratedRaycast;

type Vec3 = [number, number, number];
type Controls = ComponentRef<typeof OrbitControls>;

export interface SurfacePick {
  mesh: string;
  local: Vec3;
  world: Vec3;
  normal: Vec3;
  orbit: [number, number];
}

export interface MeshPin {
  key: string;
  num: number | string;
  mesh: string;
  world: Vec3;
  normal: Vec3;
  selected: boolean;
}

const round = (v: THREE.Vector3): Vec3 => [v.x, v.y, v.z].map((n) => Math.round(n * 10000) / 10000) as Vec3;

function meshName(object: THREE.Object3D): string {
  for (let node: THREE.Object3D | null = object; node; node = node.parent) {
    if (node.name.trim()) return node.name;
  }
  return `Mesh_${object.id}`;
}

function disposeScene(scene: THREE.Object3D) {
  scene.traverse((node) => {
    if (!(node instanceof THREE.Mesh)) return;
    const geometry = node.geometry as THREE.BufferGeometry;
    disposeBoundsTree.call(geometry);
    geometry.dispose();
    const material = node.material as THREE.Material | THREE.Material[];
    const materials = Array.isArray(material) ? material : [material];
    for (const entry of materials) {
      for (const value of Object.values(entry)) if (value instanceof THREE.Texture) value.dispose();
      entry.dispose();
    }
  });
}

function Model({
  url,
  pick,
  onPick,
  controls,
}: {
  url: string;
  pick: boolean;
  onPick?: (pick: SurfacePick) => void;
  controls: RefObject<Controls | null>;
}) {
  const gltf = useLoader(GLTFLoader, url);
  useEffect(() => {
    gltf.scene.traverse((node) => {
      if (node instanceof THREE.Mesh) computeBoundsTree.call(node.geometry as THREE.BufferGeometry);
    });
    return () => {
      disposeScene(gltf.scene);
      useLoader.clear(GLTFLoader, url);
    };
  }, [gltf, url]);
  const click = (e: ThreeEvent<MouseEvent>) => {
    if (!pick || !onPick || !e.face || e.delta > 4) return;
    e.stopPropagation();
    const orbit = controls.current;
    const deg = (rad: number) => Math.round(THREE.MathUtils.radToDeg(rad) * 100) / 100;
    const normalMatrix = new THREE.Matrix3().getNormalMatrix(e.object.matrixWorld);
    const worldNormal = e.face.normal.clone().applyMatrix3(normalMatrix).normalize();
    onPick({
      mesh: meshName(e.object),
      local: round(e.object.worldToLocal(e.point.clone())),
      world: round(e.point),
      normal: round(worldNormal),
      orbit: orbit ? [deg(orbit.getAzimuthalAngle()), deg(orbit.getPolarAngle())] : [0, 0],
    });
  };
  return <primitive object={gltf.scene} onClick={click} />;
}

class ViewerBoundary extends Component<{ fallback: ReactNode; children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  override render() {
    return this.state.failed ? this.props.fallback : this.props.children;
  }
}

/** 基于 R3F 的 .glb 检视器；pick 模式下点击表面拾取 Mesh 名称、局部/世界坐标与法线。 */
export function ModelView({
  url,
  axes = true,
  pick = false,
  pins = [],
  onPick,
  fallback,
}: {
  url: string;
  axes?: boolean;
  pick?: boolean;
  pins?: readonly MeshPin[];
  onPick?: (pick: SurfacePick) => void;
  fallback: ReactNode;
}) {
  const controls = useRef<Controls | null>(null);
  return (
    <ViewerBoundary fallback={fallback}>
      <Canvas
        frameloop="demand"
        dpr={[1, 2]}
        camera={{ position: [2.6, 1.9, 2.6], fov: 38, near: 0.01, far: 1000 }}
        style={{ background: "var(--vp-bg)", cursor: pick ? "crosshair" : "grab" }}
      >
        <ambientLight intensity={0.75} />
        <hemisphereLight args={["#ffffff", "#8a8f9c", 0.6]} />
        <directionalLight position={[3, 5, 4]} intensity={1.5} />
        {axes && (
          <>
            <gridHelper args={[4, 8, "#9aa0ad", "#c3c7d0"]} />
            <axesHelper args={[1.2]} />
          </>
        )}
        <Suspense fallback={null}>
          <Bounds fit clip observe margin={1.25}>
            <Model url={url} pick={pick} controls={controls} {...(onPick ? { onPick } : {})} />
          </Bounds>
        </Suspense>
        {pins.map((pin) => (
          <Html
            key={pin.key}
            position={[
              pin.world[0] + pin.normal[0] * 0.005,
              pin.world[1] + pin.normal[1] * 0.005,
              pin.world[2] + pin.normal[2] * 0.005,
            ]}
            zIndexRange={[20, 0]}
          >
            <span className={`mesh-pin ${pin.selected ? "on" : ""}`}>
              <i />
              <b className="mono">
                #{pin.num} {pin.mesh}
              </b>
            </span>
          </Html>
        ))}
        <OrbitControls ref={controls} makeDefault enableDamping={false} />
      </Canvas>
    </ViewerBoundary>
  );
}
