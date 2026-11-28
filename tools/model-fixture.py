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


def landmark_values() -> list[float]:
    """Landmarken-Offsets je Anker: fünf Punkte, relativ zum Anker.

    Anker 0 bekommt fünf Punkte innerhalb seiner 2×2-Fläche, alle anderen
    Anker neutrale Offsets (die aber wegen der Zuversicht verworfen werden).
    Die Offsets sind so gewählt, dass sie mit Varianz 0.1 und Ankerkante 2.0
    auf ±0.12 Pixel fallen — die Punkte liegen damit dicht am Ankerzentrum.
    """
    values: list[float] = []
    pattern = [(-0.5, -0.5), (0.5, -0.5), (0.0, 0.0), (-0.4, 0.6), (0.4, 0.6)]
    for index in range(ANCHORS):
        if index == 0:
            for dx, dy in pattern:
                values.extend([dx, dy])
        else:
            values.extend([0.0] * 10)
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

    nodes = [
        helper.make_node("Constant", [], ["loc"], value=loc),
        helper.make_node("Constant", [], ["conf"], value=conf),
    ]
    outputs = [
        helper.make_tensor_value_info("loc", TensorProto.FLOAT, [1, ANCHORS, 4]),
        helper.make_tensor_value_info("conf", TensorProto.FLOAT, [1, ANCHORS, 2]),
    ]

    # Ein Modell ohne Landmarken ist der Normalfall vieler Exporte; die
    # Softmax-Variante bleibt deshalb ohne, damit sich beide Fälle prüfen
    # lassen (face-embedding AC-1 und AC-7).
    if mode == "logits":
        landms = helper.make_tensor(
            "landms_data", TensorProto.FLOAT, [1, ANCHORS, 10], landmark_values()
        )
        nodes.append(helper.make_node("Constant", [], ["landms"], value=landms))
        outputs.append(
            helper.make_tensor_value_info("landms", TensorProto.FLOAT, [1, ANCHORS, 10])
        )

    graph = helper.make_graph(
        nodes=nodes,
        name="retinaface-fixture",
        inputs=[
            helper.make_tensor_value_info(
                "input", TensorProto.FLOAT, [1, 3, INPUT_SIZE, INPUT_SIZE]
            )
        ],
        outputs=outputs,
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


def embedding_model(path: str) -> None:
    """Erzeugt ein ArcFace-förmiges Modell, das einen konstanten Vektor liefert.

    Eingabe 112×112, Ausgabe 512 Werte. Der Vektor ist kein Zufall: Er ist so
    gewählt, dass er sich auf Länge eins skalieren lässt und sich von einem
    zweiten Fixture (andere Richtung) klar unterscheidet — damit lässt sich
    prüfen, dass gespeicherte und gelesene Vektoren dieselben sind.
    """
    values = [0.0] * 512
    for index in range(512):
        # Erste Hälfte positiv, zweite negativ: Länge deutlich über null.
        values[index] = 1.0 if index % 2 == 0 else -1.0

    output = helper.make_tensor("embedding_data", TensorProto.FLOAT, [1, 512], values)
    graph = helper.make_graph(
        nodes=[helper.make_node("Constant", [], ["embedding"], value=output)],
        name="arcface-fixture",
        inputs=[
            helper.make_tensor_value_info("input", TensorProto.FLOAT, [1, 3, 112, 112])
        ],
        outputs=[helper.make_tensor_value_info("embedding", TensorProto.FLOAT, [1, 512])],
    )
    model = helper.make_model(
        graph,
        producer_name="photopersons-fixture",
        opset_imports=[helper.make_opsetid("", 13)],
    )
    model.ir_version = 9
    onnx.checker.check_model(model)
    onnx.save(model, path)
    print(f"{path}: 512 Dimensionen, 112x112 Eingabe")


def main_embedding(path: str) -> None:
    embedding_model(path)


if __name__ == "__main__":
    if "--type=embedding" in sys.argv[1:]:
        targets = [item for item in sys.argv[1:] if not item.startswith("--")]
        main_embedding(targets[0] if targets else "embedding-fixture.onnx")
        raise SystemExit(0)

    arguments = [item for item in sys.argv[1:] if not item.startswith("--mode")]
    mode = "logits"
    for item in sys.argv[1:]:
        if item.startswith("--mode="):
            mode = item.split("=", 1)[1]
    target = arguments[0] if arguments else "detector-fixture.onnx"
    if mode not in {"logits", "softmax"}:
        raise SystemExit(f"unbekannter Modus: {mode} (logits | softmax)")
    main(target, mode)
