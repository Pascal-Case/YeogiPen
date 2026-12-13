# 여기펜 배포 가이드

평소에는 `develop`에서 작업합니다. 배포할 때만 검증을 마친 변경을 `main`으로 옮기고 버전 태그를 붙입니다.

| 이름 | 역할 |
| --- | --- |
| `develop` | 일상적인 기능 개발, 버그 수정, 기여자의 Pull Request를 받는 브랜치 |
| `main` | 사용자가 처음 보게 되는 기본 브랜치. 배포할 수 있는 상태로 유지 |
| `v0.1.4` 같은 태그 | 한 버전을 만든 커밋에 붙이는 고정된 이름 |
| GitHub Release | 태그에 설명과 Windows ZIP을 첨부하는 다운로드 페이지 |

## 처음 한 번만

이미 GitHub에 두 브랜치가 올라가 있다면 이 단계는 건너뜁니다. 새 PC에서는 저장소를 복제한 뒤 `git switch develop`을 실행하면 됩니다.

1. GitHub에 빈 공개 저장소를 만듭니다. 여기펜에 이미 README, MIT 라이선스, `.gitignore`가 있으므로 초기 파일 추가는 모두 끕니다.
2. 공개할 파일과 기존 커밋의 이메일을 확인합니다. `git log --format="%h %ae %ce"`로 작성자와 커미터의 이메일을 볼 수 있습니다. [GitHub 비공개 이메일](https://docs.github.com/en/account-and-profile/reference/email-addresses-reference)을 쓰려면 GitHub의 **Settings → Emails**에서 주소를 복사한 뒤 `git config --local user.email "복사한 주소"`를 실행합니다. 설정 이후 만드는 커밋과 태그에 적용됩니다. 과거 이력은 그대로 남습니다.
3. 아래 명령은 로컬에 `main`과 `develop`이 있고 원격이 아직 없을 때, 저장소 루트에서 PowerShell 7로 한 줄씩 실행합니다. 오류가 나오면 그 단계에서 멈추고 원인을 확인하세요.

```powershell
git status --short --branch
git remote -v
git remote add origin https://github.com/Pascal-Case/YeogiPen.git
git push -u origin main
git push -u origin develop
git switch develop
```

GitHub 기본 브랜치가 `main`인지 확인합니다. [Actions](https://github.com/Pascal-Case/YeogiPen/actions)에서 **Windows** 검사가 통과하면 첫 태그를 올릴 수 있습니다. 이미 `main`에 준비한 첫 버전은 아래 **태그 올리기**부터 진행합니다.

## 평소 작업

```powershell
git switch develop
git pull --ff-only origin develop
```

코드를 수정하고 검사합니다.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
git status --short
```

수정한 파일만 골라 커밋하고 `git push origin develop`으로 올리세요. 예를 들어 도구 막대만 수정했다면 `git add -- src/toolbar.rs` 다음에 `git commit -m "fix: 도구 막대 위치 보정"`을 실행합니다. **Windows** 검사는 두 브랜치에 푸시하거나 Pull Request를 열 때도 실행됩니다.

## 다음 버전 준비

현재 `0.1.4`에서 버그를 고치면 `0.1.5`, 새 기능을 묶어 배포하면 `0.2.0`처럼 정합니다. 사용 방법과 호환성 기준이 안정되면 `1.0.0`을 검토합니다.

1. `develop`에서 [Cargo.toml](../Cargo.toml)의 `version`을 수정합니다. 숫자 앞에 `v`를 붙이지 않습니다.
2. `cargo check`로 [Cargo.lock](../Cargo.lock)을 갱신합니다. 변경 내역에서 관련 없는 의존성 변경이 없는지 확인합니다.
3. [CHANGELOG.md](../CHANGELOG.md)의 `## 다음 버전` 아래에 `## v0.1.5` 같은 제목을 한 번만 쓰고, 그 아래에 사용자가 체감할 변경과 주의점을 적습니다. 다음 `## ` 제목 전까지가 릴리스 본문입니다.
4. 위 검사를 반복한 뒤 아래처럼 배포용 ZIP을 확인하고 변경을 올립니다. 예시의 버전은 실제 버전에 맞춰 바꿉니다.

```powershell
.\package.ps1 -ReleaseTag v0.1.5
git diff -- Cargo.toml Cargo.lock CHANGELOG.md
git add -- Cargo.toml Cargo.lock CHANGELOG.md
git commit -m "release: 여기펜 v0.1.5 준비"
git push origin develop
```

`develop` 검사가 통과하고 작업 폴더가 깨끗하면 `main`을 같은 커밋으로 이동합니다.

```powershell
git switch main
git pull --ff-only origin main
git merge --ff-only develop
git push origin main
```

`--ff-only`가 실패하면 두 브랜치에서 각각 변경한 내용을 확인하고 `develop`에서 통합한 뒤 다시 검사합니다. 강제 푸시는 피하세요.

## 태그 올리기

`main`의 **Windows** 검사가 통과했는지 확인합니다. 첫 버전은 `v0.1.4`입니다. 다음 배포부터는 첫 줄의 값만 해당 버전으로 바꾸세요.

```powershell
$tag = 'v0.1.4'
git switch main
git pull --ff-only origin main
git status --short --branch
git log -1 --oneline
.\package.ps1 -ReleaseTag $tag
```

작업 폴더가 깨끗하고, 커밋과 `build/release-notes.md`가 의도한 내용인지 확인합니다. 태그가 로컬에 이미 있다면 `git show --no-patch $tag`로 대상만 확인하고 `git tag -a`는 건너뜁니다.

```powershell
git tag -a $tag -m "여기펜 $tag"
git push origin "refs/tags/$tag"
git switch develop
```

태그를 올리면 GitHub Actions가 해당 커밋이 `main` 이력에 있는지 확인하고 Windows에서 다시 검사·빌드합니다. 태그와 앱 버전이 다르거나 변경 기록이 비어 있으면 중단됩니다. 검사에 성공하면 [GitHub CLI](https://cli.github.com/manual/gh_release_create)가 **릴리스 초안**을 만듭니다. 이때 태그와 소스는 공개되고 다운로드용 ZIP은 초안에 남습니다.

## 초안 검토와 공개

1. [Releases](https://github.com/Pascal-Case/YeogiPen/releases)에서 해당 버전의 **Draft**를 열고 태그, 본문, ZIP과 `.zip.sha256` 두 파일을 확인합니다.
2. 두 파일을 같은 폴더에 내려받습니다. 그 폴더에서 다음 명령이 `True`를 반환하는지 확인합니다. 아래 예시의 파일명은 실제 버전에 맞춥니다.

   ```powershell
   $zip = 'YeogiPen-0.1.4-windows-x64.zip'
   (Get-FileHash $zip -Algorithm SHA256).Hash -eq (Get-Content "$zip.sha256" -Raw).Split(' ')[0]
   ```

3. 압축을 풀어 실행합니다. 펜과 텍스트 입력, 모니터 이동, 도구 막대 접기, PNG 저장, 트레이에서 종료를 확인합니다.
4. [릴리스 편집 화면](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository)에서 **Publish release**를 누릅니다. 공개 페이지에서 ZIP을 받을 수 있는지 확인합니다.

일시적인 빌드 오류는 **Actions → 실패한 실행 → Re-run failed jobs**에서 재시도합니다. 이미 초안이 있다면 첨부 파일을 확인한 뒤 그 초안을 편집합니다. 공개한 버전에서 문제가 발견되면 기존 태그를 옮기지 않고 `develop`에서 수정해 새 버전을 배포합니다.
