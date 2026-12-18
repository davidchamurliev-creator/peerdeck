import { useEffect, useState, type CSSProperties, type ReactNode } from "react";

interface SafeImageProps {
  src?: string | null;
  alt: string;
  className?: string;
  style?: CSSProperties;
  fallback?: ReactNode;
  onClick?: (event: React.MouseEvent<HTMLImageElement>) => void;
}

export function SafeImage({
  src,
  alt,
  className,
  style,
  fallback = null,
  onClick
}: SafeImageProps) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [src]);

  if (!src || failed) {
    return <>{fallback}</>;
  }

  return (
    <img
      src={src}
      alt={alt}
      className={className}
      style={style}
      onClick={onClick}
      onError={() => setFailed(true)}
    />
  );
}
