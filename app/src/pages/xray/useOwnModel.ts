// The owner's own 3D model in place of the drawn shell.
import { useEffect, useRef, useState, type RefObject } from "react";
import { call } from "../../api";
import { BodyType } from "../../api";
import type { VehicleGenerationInfo } from "../../api";
import { translator } from "../../i18n";
import { setXrayModel, useGarage } from "../../state/garage";
import type { CarLayout } from "../../xray/layout";
import type { XrayScene } from "../../xray/scene";
import { readModel } from "./support";

const tr = translator("caruspex::XrayPage");

// The car of the brand (resources/brand/holo-car.glb), the shell of every
// passenger car without a model of its own.
const BRAND_MODEL = "/holo-car.glb";
// Its own engine block would stand in the drawn engine, and its headlights
// float where the bonnet was taken off to show the engine.
const LEFT_OUT = /^(Engine|BodyHeadlights)$/;
// It is a low coupe: these keep the drawn shell, which has their shape.
const DRAWN = new Set([BodyType.Van, BodyType.Pickup, BodyType.Motorcycle, BodyType.Truck]);

async function readBrandModel(): Promise<ArrayBuffer> {
  const answer = await fetch(BRAND_MODEL);
  if (!answer.ok) throw new Error(`${BRAND_MODEL}: ${answer.status}`);
  return answer.arrayBuffer();
}

export function useOwnModel({
  vin,
  shown,
  sceneRef,
  mode,
  layout,
  body,
}: {
  vin: string;
  shown: VehicleGenerationInfo | null;
  sceneRef: RefObject<XrayScene | null>;
  mode: "idle" | "loading" | "3d" | "2d";
  layout: CarLayout | null;
  body: BodyType;
}) {
  // Kept per car in the garage; a car that is not in the garage keeps it for
  // this session only.
  const garageCar = useGarage((s) => (vin ? (s.cars.find((c) => c.vin === vin) ?? null) : null));
  const [sessionModel, setSessionModel] = useState<{ path: string; turned: boolean } | null | undefined>(undefined);
  useEffect(() => setSessionModel(undefined), [vin]);
  const savedModel = garageCar?.xrayModel ? { path: garageCar.xrayModel, turned: !!garageCar.xrayModelTurned } : null;
  const ownModel = shown ? (sessionModel ?? null) : sessionModel === undefined ? savedModel : sessionModel;
  const [modelState, setModelState] = useState<{ path: string; state: "loading" | "shown" | "error"; error?: string } | null>(null);
  const brandModel = !ownModel && !DRAWN.has(body);
  const loadedPath = useRef("");
  useEffect(() => {
    const scene = sceneRef.current;
    // A new scene starts without the model.
    if (!scene || mode !== "3d") loadedPath.current = "";
    if (!scene || mode !== "3d" || !layout) return;
    if (brandModel) {
      if (loadedPath.current === BRAND_MODEL) return;
      loadedPath.current = BRAND_MODEL;
      setModelState(null);
      void readBrandModel()
        .then((data) => {
          // Another model was picked meanwhile.
          if (loadedPath.current !== BRAND_MODEL) return;
          return scene.loadShell(data, { turned: false, without: LEFT_OUT }).then(() => {
            // A van was chosen while it loaded: that one keeps its drawn shell.
            if (loadedPath.current === "") scene.clearShell();
          });
        })
        // Then the drawn shell stays.
        .catch((e: unknown) => console.warn(e));
      return;
    }
    if (!ownModel) {
      if (loadedPath.current) scene.clearShell();
      loadedPath.current = "";
      setModelState(null);
      return;
    }
    if (loadedPath.current === ownModel.path) {
      scene.turnShell(ownModel.turned);
      return;
    }
    loadedPath.current = ownModel.path;
    setModelState({ path: ownModel.path, state: "loading" });
    void readModel(ownModel.path)
      .then(({ data, files }) => scene.loadShell(data, { turned: ownModel.turned, files }))
      .then(
        () => setModelState({ path: ownModel.path, state: "shown" }),
        (e: unknown) => {
          loadedPath.current = "";
          setModelState({ path: ownModel.path, state: "error", error: e instanceof Error ? e.message : String(e) });
        },
      );
    // layout is only needed to be there; the scene re-places the model itself.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ownModel?.path, ownModel?.turned, brandModel, mode, layout !== null]);
  const keepModel = (model: { path: string; turned: boolean } | null) => {
    setSessionModel(model);
    if (garageCar && !shown) setXrayModel(garageCar.vin, model?.path ?? "", model?.turned ?? false);
  };
  const pickModel = async () => {
    const path = await call("pick_open_path", {
      title: tr("Eigenes 3D-Modell laden"),
      filters: [{ name: tr("3D-Modell (glTF)"), extensions: ["glb", "gltf"] }],
    }).catch(() => null);
    if (path) keepModel({ path, turned: false });
  };

  return { garageCar, setSessionModel, ownModel, modelState, keepModel, pickModel };
}
