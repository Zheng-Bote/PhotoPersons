"""Erzeugt ein winziges RetinaFace-förmiges ONNX-Modell als Testfixture.

Das Modell rechnet nichts: Es gibt zwei konstante Tensoren aus, `loc` und
`conf`. Damit lässt sich die Verarbeitungskette vollständig prüfen — Sitzung
laden, Eingabe binden, Ausgabe lesen, Anker zuordnen, Boxen dekodieren, NMS —
ohne echte Gewichte mitzuliefern.

Eingabe:  input float32 [1, 3, 32, 32]
Ausgabe:  loc   float32 [1, 42, 4]   Anker-Offsets
          conf  float32 [1, 42, 2]   [Hintergrund, Gesicht]

Zwei Varianten, weil der Detektor beides können muss:

    --mode logits   conf sind rohe Logits (0 gegen -20)
    --mode softmax  conf sind bereits Wahrscheinlichkeiten (1e-9 gegen 1.0)

42 Anker = (4*4 + 2*2 + 1*1) Zellen * 2 Anker bei den Strides 8/16/32 auf 32x32.
Anker 0 trägt ein Gesicht mit hoher Zuversicht und neutralen Offsets; alle anderen
Anker bleiben Hintergrund.
"""

from __future__ import annotations

import sys

import onnx
from onnx import TensorProto, helper

INPUT_SIZE = 32
CELLS = (INPUT_SIZE // 8) ** 2 + (INPUT_SIZE // 16) ** 2 + (INPUT_SIZE // 32) ** 2
ANCHORS = CELLS * 2


def loc_values() -> list[float]:
    values = [0.0] * (ANCHORS * 4)
    return values


def conf_values(mode: str) -> list[float]:
    """Zuversichten für alle Anker; nur Anker 0 trägt ein Gesicht."""
    values: list[float] = []
    for index in range(ANCHORS):
        if mode == "softmax":
            values.extend([1e-9, 1.0] if index == 0 else [1.0, 1e-9])
        elif index == 0:
            values.extend([0.0, 20.0])
        else:
            values.extend([0.0, -20.0])
    return values


def main(path: str, mode: str = "logits") -> None:
    loc = helper.make_tensor("loc_data", TensorProto.FLOAT, [1, ANCHORS, 4], loc_values())
    conf = helper.make_tensor(
        "conf_data", TensorProto.FLOAT, [1, ANCHORS, 2], conf_values(mode)
    )

    graph = helper.make_graph(
        nodes=[
            helper.make_node("Constant", [], ["loc"], value=loc),
            helper.make_node("Constant", [], ["conf"], value=conf),
        ],
        name="retinaface-fixture",
        inputs=[
            helper.make_tensor_value_info(
                "input", TensorProto.FLOAT, [1, 3, INPUT_SIZE, INPUT_SIZE]
            )
        ],
        outputs=[
            helper.make_tensor_value_info("loc", TensorProto.FLOAT, [1, ANCHORS, 4]),
            helper.make_tensor_value_info("conf", TensorProto.FLOAT, [1, ANCHORS, 2]),
        ],
    )

    model = helper.make_model(
        graph,
        producer_name="photopersons-fixture",
        opset_imports=[helper.make_opsetid("", 13)],
    )
    model.ir_version = 9

    onnx.checker.check_model(model)
    onnx.save(model, path)
    print(f"{path}: {ANCHORS} Anker, {INPUT_SIZE}x{INPUT_SIZE} Eingabe, conf={mode}")


if __name__ == "__main__":
    arguments = [item for item in sys.argv[1:] if not item.startswith("--mode")]
    mode = "logits"
    for item in sys.argv[1:]:
        if item.startswith("--mode="):
            mode = item.split("=", 1)[1]
    target = arguments[0] if arguments else "detector-fixture.onnx"
    if mode not in {"logits", "softmax"}:
        raise SystemExit(f"unbekannter Modus: {mode} (logits | softmax)")
    main(target, mode)
