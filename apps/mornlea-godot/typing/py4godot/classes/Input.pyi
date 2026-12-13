from py4godot.classes.Object import Object

class MouseMode:
    MOUSE_MODE_VISIBLE: int
    MOUSE_MODE_CAPTURED: int

class Input(Object):
    @staticmethod
    def instance() -> Input: ...
    def is_action_pressed(self, action: str) -> bool: ...
    def set_mouse_mode(self, mode: int) -> None: ...
