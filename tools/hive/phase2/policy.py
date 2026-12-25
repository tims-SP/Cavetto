"""Pick from an ordered ready list. Resources and dependencies are checked by the controller."""


def pick(ready, free):
    for task in ready:
        slot = free.get(task['role'], 0)
        if isinstance(slot, int) and (not isinstance(slot, bool)) and (slot > 0):
            return task['id']
    return None
