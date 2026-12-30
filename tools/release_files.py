"""Publish a verified local Windows package set, restoring old files on error."""
from pathlib import Path
import stat
import tempfile


def check_path(path):
    for part in [*reversed(path.parents), path]:
        try:
            info = part.lstat()
        except FileNotFoundError:
            return
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT:
            raise ValueError(f"Refusing linked path: {part}")


def publish(files, out):
    for source in files:
        target = out/source.name
        check_path(target)
        if target.exists() and not target.is_file():
            raise ValueError(f"Expected a regular file: {target}")
    # Keep backups outside the staging context so a failed restore is recoverable.
    backup = Path(tempfile.mkdtemp(dir=out, prefix=".previous-"))
    changes = []
    try:
        for source in files:
            target = out/source.name
            previous = backup/source.name if target.exists() else None
            if previous:
                target.rename(previous)
                changes.append((target, previous))
            source.rename(target)
            if not previous:
                changes.append((target, None))
    except BaseException as error:
        for target, previous in reversed(changes):
            try:
                if previous:
                    previous.replace(target)
                else:
                    target.unlink(missing_ok=True)
            except OSError as failure:
                error.add_note(f"Rollback failed for {target}: {failure}. Check {backup}")
        if not any(backup.iterdir()):
            backup.rmdir()
        raise
    for _, previous in changes:
        if previous:
            previous.unlink()
    backup.rmdir()
