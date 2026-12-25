import { describe, expect, test } from "bun:test"
import {
  extractShellCommandFromLine,
  isCommandSafeForHistory,
  isPasswordPromptLine,
  isSensitiveCommand,
  lineEchoesCandidate,
  sanitizeCommandHistory,
} from "../commandPrivacy"

describe("isSensitiveCommand", () => {
  test("识别命令行内嵌的密码参数", () => {
    const samples = [
      "sshpass -p 'My P@ss word' ssh user@example.com",
      'sshpass -p"abc123" ssh user@example.com',
      "sudo sshpass -psecret123 scp a host:/tmp",
      "mysql -uroot -pSecret123 app",
      'mysql -h localhost -p"pw with space"',
      "mysqldump --password=secret123 app > dump.sql",
      "mariadb -psecret -e 'show databases'",
      "docker login -u bob -p s3cret",
      "docker login -ps3cret",
      "docker login --password=s3cret",
      "podman login registry.example.com --password s3cret",
      "docker --context remote login -p topsecret",
      "redis-cli -a secretpass",
      "redis-cli -asecretpass --scan",
      "redis-cli --pass secretpass ping",
      "curl -u admin:secret https://example.com/api",
      "curl -uadmin:secret https://example.com",
      "curl --user admin:secret https://example.com",
      "curl --proxy-user admin:proxysecret https://example.com",
      "wget --password=secret https://example.com/file",
      "lftp -u user,pass ftp://example.com",
      "smbclient //nas/share -U user%pass",
      "htpasswd -b /etc/nginx/.htpasswd admin newpass",
      "htpasswd -bc /etc/nginx/.htpasswd admin newpass",
    ]
    for (const cmd of samples) {
      expect(isSensitiveCommand(cmd), cmd).toBe(true)
    }
  })

  test("识别 URL userinfo、密钥赋值、认证头与私钥内容", () => {
    const samples = [
      "git clone https://user:ghp_token123@github.com/org/repo.git",
      "psql postgres://alice:s3cr3t@db.internal:5432/app",
      "mysql --defaults-extra-file=x -h mysql://root:123456@127.0.0.1/db",
      "curl 'https://api.example.com/items?token=abcdef123456'",
      "PGPASSWORD=supersecret psql -h db -U alice",
      "export API_TOKEN=abc123xyz",
      "export TOKEN='my secret token'",
      'JWT_SECRET="jwt-secret-value" node server.js',
      "AWS_SECRET_ACCESS_KEY=AKIAxxxx aws s3 ls",
      "SSHPASS=topsecret sshpass -e ssh host",
      "MYSQL_ROOT_PASSWORD=rootpw docker compose up",
      "kubectl create secret generic db --from-literal=password=Sup3rSecret",
      "npm config set //registry.npmjs.org/:_authToken=npm_abcdef123",
      "curl -H 'Authorization: Bearer sk-live-123456' https://api.example.com",
      "curl -H 'Proxy-Authorization: Basic dXNlcjpwYXNz' https://example.com",
      "curl -H 'X-Api-Key: key-abcdef' https://api.example.com",
      "echo '-----BEGIN OPENSSH PRIVATE KEY-----' > /tmp/k",
      "mysql -e \"ALTER USER 'root'@'localhost' IDENTIFIED BY 'NewPass123'\"",
      "redis-cli CONFIG SET requirepass newredispass",
      "echo 'MySudoPass' | sudo -S whoami",
      "printf '%s\\n' secretpw | docker login --password-stdin",
      "echo ghp_token123 | gh auth login --with-token",
      "sudo -S id <<< 'sudopassword'",
    ]
    for (const cmd of samples) {
      expect(isSensitiveCommand(cmd), cmd).toBe(true)
    }
  })

  test("不误伤普通命令、端口映射与交互式密码参数", () => {
    const samples = [
      "ls -la",
      "cd /var/log",
      "sudo apt update",
      "sudo docker ps",
      "ssh user@example.com",
      "ssh -p 2222 user@example.com",
      "scp -P 2222 file.txt user@example.com:/tmp/",
      "mysql -u root -p",
      "mysql -u root -p my_database",
      "mysql --password",
      "docker run -p 8080:80 -e FOO=bar nginx",
      "docker run -p 127.0.0.1:5432:5432 postgres",
      "docker login -u bob",
      "docker ps --filter name=login",
      "grep -rn password src/",
      "grep --color=always token app.log",
      "echo password",
      "cat /etc/passwd",
      "passwd",
      "curl -u admin https://example.com",
      "TOKENIZERS_PARALLELISM=false python train.py",
      "SSHPASSWORD_REF=$SSHPASS echo ok",
      'sshpass -p "$SSHPASS" ssh user@host',
      'mysql -u root -p"$MYSQL_PWD" dbname',
      'curl -u "admin:$API_SECRET" https://example.com',
      "export NPM_TOKEN=$NPM_TOKEN npm publish",
      "TOKEN=$CI_JOB_TOKEN ./deploy.sh",
      "docker login --password-stdin -u bob",
      "pass",
    ]
    for (const cmd of samples) {
      expect(isSensitiveCommand(cmd), cmd).toBe(false)
    }
  })
})

describe("isPasswordPromptLine", () => {
  test("识别常见密码与口令提示", () => {
    const prompts = [
      "[sudo] password for vcyang: ",
      "[sudo: authenticate] Password: ",
      "[sudo] 密码：",
      "Password: ",
      "password:",
      "user@192.168.1.10's password: ",
      "Enter password: ",
      "Enter the password for Administrator: ",
      "Enter passphrase for key '/Users/a/.ssh/id_ed25519': ",
      "Current password: ",
      "New password: ",
      "Retype new password: ",
      "(current) UNIX password: ",
      "New UNIX password: ",
      "Confirm password: ",
      "Password (user@host): ",
      "密码: ",
      "请输入密码：",
      "口令：",
      "Passwort: ",
      "Contraseña: ",
      "Mot de passe : ",
      "Пароль: ",
      // 提示后已经跟了回显内容的形态（用于防御 echo 未关的场景）
      "Password: someTypedText",
      "passphrase",
      "Password",
    ]
    for (const line of prompts) {
      expect(isPasswordPromptLine(line), line).toBe(true)
    }
  })

  test("不把包含 password 字样的 shell 命令行误判为密码提示", () => {
    const lines = [
      "user@host:~$ ls -la",
      "user@host:~$ grep password /etc/shadow",
      "$ echo password:",
      "❯ grep -rn password .",
      "% echo 'Password: test'",
      "root@host:~# cat passwords.txt",
      "$ sudo grep password x:",
      "PS C:\\Users\\a> echo password",
      "C:\\Users\\a>findstr password file.txt",
      "",
      "$ ",
    ]
    for (const line of lines) {
      expect(isPasswordPromptLine(line), line).toBe(false)
    }
  })

  test("兼容颜色等 ANSI 序列包裹的密码提示", () => {
    expect(isPasswordPromptLine("\x1b[32m[sudo]\x1b[0m password for root: ")).toBe(true)
    expect(isPasswordPromptLine("$ \x1b[33mgrep\x1b[0m password foo")).toBe(false)
  })
})

describe("extractShellCommandFromLine", () => {
  test("提取常见 Unix / Windows 提示符后的命令", () => {
    expect(extractShellCommandFromLine("$ ls -la")).toBe("ls -la")
    expect(extractShellCommandFromLine("user@host:/var/log$ tail -n 10 syslog")).toBe("tail -n 10 syslog")
    expect(extractShellCommandFromLine("[root@web ~]# systemctl status nginx")).toBe("systemctl status nginx")
    expect(extractShellCommandFromLine("❯ git status")).toBe("git status")
    expect(extractShellCommandFromLine("~/project ➜ git status")).toBe("git status")
    expect(extractShellCommandFromLine("% whoami")).toBe("whoami")
    expect(extractShellCommandFromLine("PS C:\\Users\\admin> Get-Process")).toBe("Get-Process")
    expect(extractShellCommandFromLine("C:\\Users\\admin>dir")).toBe("dir")
    expect(extractShellCommandFromLine("C:\\Users\\admin> dir")).toBe("dir")
    expect(extractShellCommandFromLine("\x1b[32m$\x1b[0m git status")).toBe("git status")
  })

  test("拒绝无明确提示符、空命令、前导空格与密码提示后的文本", () => {
    expect(extractShellCommandFromLine("just some output")).toBe("")
    expect(extractShellCommandFromLine("mysql> select 1")).toBe("")
    expect(extractShellCommandFromLine("$ ")).toBe("")
    expect(extractShellCommandFromLine("$  secret-with-space")).toBe("")
    expect(extractShellCommandFromLine("[sudo] password for u: ")).toBe("")
  })
})

describe("lineEchoesCandidate 与 isCommandSafeForHistory", () => {
  test("回显校验只认可提示符之后真实回显出来的命令尾部", () => {
    expect(lineEchoesCandidate("user@host:~$ git status", "git status")).toBe(true)
    expect(lineEchoesCandidate("$ ls", "ls")).toBe(true)
    expect(lineEchoesCandidate("C:\\Users\\a>dir", "dir")).toBe(true)
    // 密码未回显，行尾仍是提示符
    expect(lineEchoesCandidate("[sudo] password for user: ", "MySecret123")).toBe(false)
    // 密码恰好是提示行里的子串也不能误判
    expect(lineEchoesCandidate("[sudo] password for user: ", "sudo")).toBe(false)
    expect(lineEchoesCandidate("Password: ", "Password")).toBe(false)
    // 无提示符、整行恰好等于候选串，无法区分提示符本身，保守不认
    expect(lineEchoesCandidate("secret", "secret")).toBe(false)
    // 冒号结尾的普通交互提示（如 read -p "Token: "）开了回显也不能学习其应答
    expect(lineEchoesCandidate("Enter token: secret123", "secret123")).toBe(false)
    expect(lineEchoesCandidate("token: abc", "abc")).toBe(false)
    expect(lineEchoesCandidate("~/dir ❯ ls -la", "ls -la")).toBe(true)
    // 含密命令即使已回显也不允许学习
    expect(lineEchoesCandidate("$ sshpass -p abc ssh h", "sshpass -p abc ssh h")).toBe(false)
  })

  test("历史准入统一拦截前导空格、超长命令与含密内容", () => {
    expect(isCommandSafeForHistory("git status")).toBe(true)
    expect(isCommandSafeForHistory("passwd")).toBe(true)
    expect(isCommandSafeForHistory("passwd root")).toBe(true)
    expect(isCommandSafeForHistory(" sudo ls")).toBe(false)
    expect(isCommandSafeForHistory("")).toBe(false)
    expect(isCommandSafeForHistory("   ")).toBe(false)
    expect(isCommandSafeForHistory("x".repeat(2049))).toBe(false)
    expect(isCommandSafeForHistory("sshpass -p pw ssh h")).toBe(false)
  })

  test("清洗存量历史：去敏感项、去重保留最新并截断上限", () => {
    const cleaned = sanitizeCommandHistory([
      "ls",
      "sshpass -p leaked ssh host",
      42,
      null,
      "git status",
      "ls",
      " leading-space",
      "curl -u a:b https://x",
    ])
    expect(cleaned).toEqual(["git status", "ls"])

    const many = Array.from({ length: 600 }, (_, i) => `echo cmd-${i}`)
    const capped = sanitizeCommandHistory(many)
    expect(capped).toHaveLength(500)
    expect(capped[0]).toBe("echo cmd-100")
    expect(capped[capped.length - 1]).toBe("echo cmd-599")
    expect(sanitizeCommandHistory("not-array")).toEqual([])
  })
})
